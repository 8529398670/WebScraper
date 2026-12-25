"""Stagehand: three verbs, act, observe and extract, each written in plain
words. It has no loop of its own, so the one here asks the model for the next
step, does it, and asks again.

Its model requests come out through a function of ours, because its own are
made inside the browser, which cannot reach the gate's model address.
"""

import asyncio
import json
import socket
import urllib.error
import urllib.request

from stagehand import Stagehand , local_browser
from stagehand._generated.models import LLMMessageGenerateResult , LLMStructuredGenerateResult

from worker.drivers.common import begin , say

# Words a JSON Schema may hold that structured answers refuse.
REFUSED = { "$schema" , "minimum" , "maximum" , "exclusiveMinimum" , "exclusiveMaximum" , "multipleOf" , "maxItems" , "uniqueItems" , "examples" , "example" , "nullable" , "propertyNames" , "patternProperties" }

NEXT = {
	"type": "object" ,
	"properties": {
		"do": { "type": "string" , "enum": [ "goto" , "act" , "extract" , "back" , "done" ] } ,
		"what": { "type": "string" , "description": "goto: the full address. act: one action, such as: click the Next link. extract: what to read off the page. back: empty. done: the full answer." } ,
	} ,
	"required": [ "do" , "what" ] ,
	"additionalProperties": False ,
}


def tidy( schema , is_names=False ):
	"""The schema as structured answers take it. `is_names`: a level whose keys are the names of fields."""
	if isinstance( schema , list ):
		return [ tidy( one ) for one in schema ]
	if not isinstance( schema , dict ):
		return schema
	if is_names:
		return { name: tidy( one ) for name , one in schema.items() }
	made = { "anyOf" if name == "oneOf" else name: tidy( one , name in ( "properties" , "$defs" , "definitions" ) ) for name , one in schema.items() if name not in REFUSED }
	if made.get( "minItems" , 0 ) > 1:
		made[ "minItems" ] = 1
	if made.get( "type" ) == "object":
		made[ "additionalProperties" ] = False
	return made


class Model:
	def __init__( self , job ):
		self.job = job
		self.is_claude = job[ "provider" ] == "anthropic"
		# Straight to the gate: it is not a public address, so not by its proxy.
		self.opener = urllib.request.build_opener( urllib.request.ProxyHandler( {} ) )

	def send( self , path , body ):
		sent = urllib.request.Request( self.job[ "base" ] + path , json.dumps( body ).encode() , { "Content-Type": "application/json" , "anthropic-version": "2026-10-21" } )
		try:
			with self.opener.open( sent , timeout=300 ) as reply:
				return json.load( reply )
		except urllib.error.HTTPError as err:
			try:
				said = json.load( err )[ "error" ][ "message" ]
			except ( ValueError , KeyError , TypeError ):
				said = "no reason given"
			raise RuntimeError( f"the AI model answered {err.code}: {said}" ) from None

	def part( self , one ):
		if one[ "type" ] == "image":
			if self.is_claude:
				return { "type": "image" , "source": { "type": "base64" , "media_type": one[ "mime" ] , "data": one[ "data" ] } }
			return { "type": "image_url" , "image_url": { "url": f"data:{one[ 'mime' ]};base64,{one[ 'data' ]}" } }
		return { "type": "text" , "text": one[ "text" ] }

	async def ask( self , system , messages , schema=None ):
		"""`messages` is ( role , parts ) pairs. Answers the text."""
		talk = [ { "role": role , "content": [ self.part( one ) for one in parts ] } for role , parts in messages ]
		body = { "model": self.job[ "model" ] }
		if self.is_claude:
			body.update( max_tokens=16_000 , messages=talk , output_config={ "effort": "low" } )
			if system:
				body[ "system" ] = system
			if schema:
				body[ "output_config" ][ "format" ] = { "type": "json_schema" , "schema": tidy( schema ) }
			reply = await asyncio.to_thread( self.send , "/v1/messages" , body )
			if reply.get( "stop_reason" ) in ( "refusal" , "max_tokens" ):
				raise RuntimeError( f"the AI model stopped early ({reply[ 'stop_reason' ]})" )
			return "".join( one[ "text" ] for one in reply[ "content" ] if one[ "type" ] == "text" )
		body[ "messages" ] = [ *( [ { "role": "system" , "content": system } ] if system else [] ) , *talk ]
		if schema:
			body[ "response_format" ] = { "type": "json_schema" , "json_schema": { "name": "answer" , "schema": tidy( schema ) } }
		reply = await asyncio.to_thread( self.send , "/v1/chat/completions" , body )
		return reply[ "choices" ][ 0 ][ "message" ][ "content" ] or ""

	async def for_stagehand( self , asked ):
		given = asked.model_dump( by_alias=True , exclude_none=True , mode="json" )
		messages = []
		for one in given[ "messages" ]:
			content = one[ "content" ] if isinstance( one[ "content" ] , list ) else [ one[ "content" ] ]
			parts = [ { "type": "image" , "data": part[ "data" ] , "mime": part.get( "mimeType" ) or part.get( "mime_type" ) } if part[ "type" ] == "image" else { "type": "text" , "text": part.get( "text" ) or json.dumps( part ) } for part in content ]
			messages.append( ( one[ "role" ] , parts ) )
		form = given.get( "responseFormat" ) or given.get( "response_format" ) or {}
		schema = form.get( "schema" ) if form.get( "type" ) == "json_schema" else None
		text = await self.ask( given.get( "systemPrompt" ) or given.get( "system_prompt" ) , messages , schema )
		answer = { "role": "assistant" , "content": { "type": "text" , "text": text } , "output_format": "json_schema" if schema else "text" }
		if schema:
			answer[ "structured_content" ] = json.loads( text )
		kind = LLMStructuredGenerateResult if schema else LLMMessageGenerateResult
		return kind.model_validate( answer )


async def work( job ):
	model = Model( job )
	with socket.create_server( ( "127.0.0.1" , 0 ) ) as free:
		port = free.getsockname()[ 1 ]
	browser = await local_browser.launch(
		executable_path=job[ "chrome" ] , port=port , args=[ flag for flag in job[ "flags" ] if not flag.startswith( "--proxy-bypass-list" ) ] , headless=False , chromium_sandbox=job[ "sandbox" ] , proxy_server=job[ "proxy" ] ,
		# Its extension talks to the browser at this one address, which the gate would refuse.
		proxy_bypass=f"<-loopback>;127.0.0.1:{port}" , user_data_dir=f"{job[ 'folder' ]}/profile" , locale=job[ "locale" ] , viewport_width=1366 , viewport_height=850 ,
	)
	try:
		tool = await Stagehand.create( browser=browser , model=model.for_stagehand )
		page = ( await browser.context.pages() )[ 0 ]
		if job[ "url" ]:
			await page.goto( job[ "url" ] , wait_until="domcontentloaded" , timeout=40_000 )
		history = []
		for step in range( 1 , job[ "steps" ] + 1 ):
			page = await browser.context.active_page() or page
			seen = ( await page.snapshot() ).formatted_tree[ :40_000 ]
			is_last = step == job[ "steps" ]
			now = "\n".join( [
				f"The task: {job[ 'task' ]}" , "" , "What you have done:" , *( history or [ "nothing yet" ] ) , "" , f"The page now: {await page.url()}" , seen , "" ,
				"This is the last step, so choose done and answer with what you have." if is_last else "Choose the next step." ,
			] )
			text = await model.ask( job[ "rules" ] + " You drive a web browser one step at a time." , [ ( "user" , [ { "type": "text" , "text": now } ] ) ] , NEXT )
			choice = json.loads( text )
			do , what = choice[ "do" ] , choice[ "what" ]
			if do == "done" or is_last:
				return what
			say( step=step , note=f"{do}: {what}"[ :200 ] )
			try:
				if do == "goto":
					if not what.startswith( ( "http://" , "https://" ) ):
						raise ValueError( "that is not a web address" )
					await page.goto( what , wait_until="domcontentloaded" , timeout=40_000 )
					came = "opened"
				elif do == "back":
					await page.go_back()
					came = "went back"
				elif do == "act":
					came = ( await tool.act( what ) ).data.message
				else:
					came = ( await tool.extract( what ) ).data.extraction
			except Exception as err:
				came = f"it did not work: {type( err ).__name__}: {str( err )[ :300 ]}"
			history.append( f"{step}. {do} {what} -> {came[ :4000 ]}" )
	finally:
		await browser.close()


begin( work )
