"""The gate: the one way out of the worker's network, in a container of its own.

Port 3128 is the proxy, which reaches public addresses only (worker/proxy.py).
Port 3129 passes requests on to the AI model the drivers use. It adds the key
here, because the browser container runs strangers' pages, and one of the
drivers runs Python its model wrote: neither may ever be able to read the key.
"""

import argparse
import asyncio
import json
import pathlib
import time
from collections import deque

import httpx
import uvicorn
from starlette.applications import Starlette
from starlette.responses import JSONResponse , StreamingResponse
from starlette.routing import Route

from worker import proxy

USUAL = { "anthropic": "https://api.anthropic.com" , "openai": "https://api.openai.com/v1" }
# The only things that can be asked for: path here -> ( provider , path there ).
PATHS = { "/anthropic/v1/messages": ( "anthropic" , "/v1/messages" ) , "/openai/v1/chat/completions": ( "openai" , "/chat/completions" ) }

parser = argparse.ArgumentParser()
parser.add_argument( "--key-file" , default="/app/model.key" )
parser.add_argument( "--provider" , choices=[ *USUAL ] , default="anthropic" )
parser.add_argument( "--base-url" , default="" )
parser.add_argument( "--model-requests-per-hour" , type=int , default=600 )
parser.add_argument( "--allow-host" , action="append" , default=[] , help="for tests: a private host that may be read" )
OPTIONS = parser.parse_args()
BASE = ( OPTIONS.base_url or USUAL[ OPTIONS.provider ] ).rstrip( "/" )
CLIENT = httpx.AsyncClient( timeout=httpx.Timeout( 300 , connect=20 ) , trust_env=False )
LATELY = deque()


def key():
	"""Read each time, so a new key needs no restart."""
	try:
		return pathlib.Path( OPTIONS.key_file ).read_text().strip()
	except OSError:
		return ""


def is_ready():
	# A model of one's own, at an address of its own, may need no key.
	return bool( key() or OPTIONS.base_url )


def refuse( status , kind , message ):
	return JSONResponse( { "type": "error" , "error": { "type": kind , "message": message } } , status )


def tidy( body ):
	"""Takes out what today's Claude models refuse and older tools still send:
	a temperature, a forced choice of tool, and thinking turned off."""
	asked = json.loads( body )
	for name in ( "temperature" , "top_p" , "top_k" ):
		asked.pop( name , None )
	if asked.get( "tool_choice" , {} ).get( "type" ) in ( "any" , "tool" ):
		asked[ "tool_choice" ] = { "type": "auto" }
	if asked.get( "thinking" , {} ).get( "type" ) not in ( None , "adaptive" ):
		del asked[ "thinking" ]
	return json.dumps( asked ).encode()


async def model( request ):
	provider , path = PATHS[ request.url.path ]
	if provider != OPTIONS.provider or not is_ready():
		return refuse( 401 , "authentication_error" , "no key has been set for this AI model" )
	now = time.monotonic()
	while LATELY and now - LATELY[ 0 ] > 3600:
		LATELY.popleft()
	if len( LATELY ) >= OPTIONS.model_requests_per_hour:
		return refuse( 400 , "invalid_request_error" , "the hourly limit on AI model requests is reached" )
	LATELY.append( now )
	headers , body = { "content-type": "application/json" } , await request.body()
	if provider == "anthropic":
		try:
			body = tidy( body )
		except ( ValueError , AttributeError ):
			return refuse( 400 , "invalid_request_error" , "the request is not the JSON it should be" )
		headers[ "x-api-key" ] = key()
		headers[ "anthropic-version" ] = request.headers.get( "anthropic-version" , "2023-06-01" )
		if "anthropic-beta" in request.headers:
			headers[ "anthropic-beta" ] = request.headers[ "anthropic-beta" ]
	elif key():
		headers[ "authorization" ] = f"Bearer {key()}"
	asked = CLIENT.build_request( "POST" , BASE + path , content=body , headers=headers )
	try:
		reply = await CLIENT.send( asked , stream=True )
	except httpx.HTTPError as err:
		return refuse( 502 , "api_error" , f"the AI model could not be reached: {type( err ).__name__}" )
	kept = { name: value for name , value in reply.headers.items() if name in ( "content-type" , "retry-after" , "request-id" ) }

	async def pieces():
		try:
			async for piece in reply.aiter_bytes():
				yield piece
		finally:
			await reply.aclose()

	return StreamingResponse( pieces() , reply.status_code , kept )


async def health( request ):
	return JSONResponse( { "ok": True , "provider": OPTIONS.provider , "is_ready": is_ready() } )


async def main():
	app = Starlette( routes=[ Route( "/health" , health ) , *( Route( path , model , methods=[ "POST" ] ) for path in PATHS ) ] )
	async with await proxy.serve( frozenset( OPTIONS.allow_host ) ):
		await uvicorn.Server( uvicorn.Config( app , host="0.0.0.0" , port=proxy.MODEL_PORT , log_level="warning" ) ).serve()


asyncio.run( main() )
