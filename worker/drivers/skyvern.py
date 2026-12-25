"""Skyvern: the model looks at pictures of the page as well as its parts. Its
server runs inside this process, with a database in memory."""

import json
import os

from skyvern import Skyvern
from skyvern.schemas.llm import LLMConfig
from skyvern.schemas.runs import RunEngine

from worker.drivers.common import Chrome , begin


def always_answer( task ):
	"""Given an address to begin at, Skyvern sets nothing to extract, and then
	ends with no answer at all."""
	from skyvern.services import task_v1_service
	run = task_v1_service.run_task

	async def run_and_extract( **asked ):
		asked[ "task" ].data_extraction_goal = asked[ "task" ].data_extraction_goal or f"The full answer to this: {task}"
		return await run( **asked )

	task_v1_service.run_task = run_and_extract


async def work( job ):
	provider = job[ "provider" ]
	model = LLMConfig(
		f"{provider}/{job[ 'model' ]}" , [] , supports_vision=True , add_assistant_prefix=False , max_completion_tokens=16_000 , temperature=None ,
		litellm_params={ "api_base": job[ "base" ] if provider == "anthropic" else f"{job[ 'base' ]}/v1" , "api_key": "kept-by-the-gate" } ,
	)
	here = os.getcwd()
	with Chrome( job ) as address:
		tool = Skyvern.local( llm_config=model , use_in_memory_db=True , settings={
			"BROWSER_TYPE": "cdp-connect" , "BROWSER_REMOTE_DEBUGGING_URL": address ,
			"ARTIFACT_STORAGE_PATH": f"{here}/artifacts" , "VIDEO_PATH": f"{here}/video" , "DOWNLOAD_PATH": f"{here}/downloads" ,
			"MAX_STEPS_PER_RUN": job[ "steps" ] , "SKYVERN_TELEMETRY": False ,
		} )
		always_answer( job[ "task" ] )
		run = await tool.run_task(
			f"{job[ 'task' ]}\n\n{job[ 'rules' ]}" ,
			# The first engine needs an address to begin at; the second finds one.
			engine=RunEngine.skyvern_v1 if job[ "url" ] else RunEngine.skyvern_v2 ,
			url=job[ "url" ] or None , max_steps=job[ "steps" ] , wait_for_completion=True , timeout=job[ "seconds" ] - 60 ,
			data_extraction_schema={ "type": "object" , "properties": { "answer": { "type": "string" , "description": "The full answer to the task" } } , "required": [ "answer" ] } ,
		)
	output = run.output
	if isinstance( output , list ) and len( output ) == 1:
		output = output[ 0 ]
	if isinstance( output , dict ) and output.get( "answer" ):
		output = output[ "answer" ]
	if not output:
		return { "error": f"{getattr( run , 'failure_reason' , None ) or 'it ended without an answer'} ({run.status})" }
	return output if isinstance( output , str ) else json.dumps( output , indent=1 , ensure_ascii=False )


begin( work )
