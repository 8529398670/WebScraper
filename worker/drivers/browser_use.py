"""browser-use: the model writes Python that drives Chrome. The Python runs
here, which is why this container has no key and no way out but the gate."""

from browser_use import Agent , Browser , ChatAnthropic , ChatOpenAI

from worker.drivers.common import Chrome , begin


async def work( job ):
	if job[ "provider" ] == "anthropic":
		# Its address is in ANTHROPIC_BASE_URL.
		model = ChatAnthropic( job[ "model" ] )
	else:
		model = ChatOpenAI( job[ "model" ] , base_url=f"{job[ 'base' ]}/v1" )
	begin_at = f" Begin at {job[ 'url' ]}." if job[ "url" ] else ""
	with Chrome( job ) as address:
		agent = Agent(
			job[ "task" ] + begin_at , llm=model , browser=Browser( cdp_url=address ) , extend_system_message=job[ "rules" ] ,
			workspace="." , judge=False , highlight_actions=False ,
		)
		result = await agent.run( max_steps=job[ "steps" ] , timeout=job[ "seconds" ] - 60 )
	if not result.text:
		return { "error": result.error or f"it ended without an answer ({result.status})" }
	notes = [ "the driver says it did not finish the task" ] if result.success is False else []
	return { "answer": result.text , "notes": notes }


begin( work )
