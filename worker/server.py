"""The worker's own HTTP server, for the app's server and nobody else.

POST /read  { method , url , ... } -> the page, or { error }
POST /live  { who , action , ... } -> what the live browser shows
POST /tasks/start { kind , ... }   -> { id } of work that takes a while (worker/tasks.py)
POST /tasks/look { id }            -> how far it is, and its files when it is done
POST /tasks/file { id , name }     -> one of its files
POST /tasks/end { id }             -> stops it and removes its files
GET /health                         -> the methods, and which can run here

It shares a Docker network with the server and publishes no port. Pages run
in this same container, so every request must also carry the token both
containers are given as a file.
"""

import argparse
import asyncio
import hmac
import json
import os
import pathlib
import shutil
import signal
import sys
import tempfile
import time
from contextlib import asynccontextmanager

import uvicorn
from starlette.applications import Starlette
from starlette.responses import FileResponse , JSONResponse
from starlette.routing import Route

from worker import chrome
from worker.methods import DOCUMENTS , METHODS
from worker.tasks import KINDS , Tasks

parser = argparse.ArgumentParser()
parser.add_argument( "--token-file" , required=True )
parser.add_argument( "--host" , default="0.0.0.0" )
parser.add_argument( "--port" , type=int , default=8100 )
parser.add_argument( "--at-once" , type=int , default=2 )
parser.add_argument( "--tasks-at-once" , type=int , default=2 )
parser.add_argument( "--tasks-folder" , default="/tasks" )
OPTIONS = parser.parse_args()
TOKEN = pathlib.Path( OPTIONS.token_file ).read_text().strip()
ROOT = pathlib.Path( __file__ ).resolve().parent.parent
# Camoucat has a Python environment of its own (docker/Dockerfile.worker).
CAMOUCAT = "/opt/camoucat/bin/python"
BUILT = pathlib.Path( "/opt/cache/camoucat" )
TURNS = asyncio.Semaphore( OPTIONS.at_once )
if len( TOKEN ) < 32:
	sys.exit( "the token file must hold at least 32 characters" )


def environment( folder ):
	"""Everything a tool writes goes in its own job's folder. Camoucat looks for
	its browser in the cache, so that is linked there."""
	cache = pathlib.Path( folder , "cache" )
	( cache / "camoucat" ).mkdir( parents=True )
	for entry in BUILT.glob( "*" ):
		( cache / "camoucat" / entry.name ).symlink_to( entry )
	return { **os.environ , "HOME": folder , "TMPDIR": folder , "XDG_CACHE_HOME": str( cache ) , "PYTHONPATH": str( ROOT ) }


def end_all( folder ):
	"""Ends every process of one job. They are known by their HOME, because a
	browser puts some of its processes in groups of their own."""
	mark = f"HOME={folder}".encode()
	for entry in pathlib.Path( "/proc" ).iterdir():
		if entry.name.isdigit() and int( entry.name ) != os.getpid():
			try:
				if mark in ( entry / "environ" ).read_bytes().split( b"\0" ):
					os.kill( int( entry.name ) , signal.SIGKILL )
			except OSError:
				pass


async def run( job ):
	seconds = { **METHODS , **DOCUMENTS }[ job[ "method" ] ][ 2 ]
	folder = tempfile.mkdtemp( prefix="job-" , dir="/tmp" )
	answer = pathlib.Path( folder , "answer.json" )
	process = None
	try:
		process = await asyncio.create_subprocess_exec(
			CAMOUCAT if job[ "method" ] == "camoucat" else sys.executable , "-m" , "worker.run_one" , str( answer ) ,
			stdin=asyncio.subprocess.PIPE , stdout=sys.stderr ,
			cwd=folder ,
			env=environment( folder ) ,
		)
		process.stdin.write( json.dumps( job ).encode() )
		process.stdin.close()
		await asyncio.wait_for( process.wait() , seconds )
		return json.loads( answer.read_text( "utf-8" ) ) if answer.exists() else { "error": "the browser stopped without an answer" }
	except asyncio.TimeoutError:
		return { "error": f"took longer than {seconds} seconds" }
	finally:
		end_all( folder )
		if process:
			await process.wait()
		shutil.rmtree( folder , ignore_errors=True )


class Live:
	"""One window at a time, held by one account. It ends when it is closed or
	left alone."""

	IDLE = 15 * 60

	def __init__( self ):
		self.lock = asyncio.Lock()
		self.process = self.folder = self.who = None
		self.used = 0.0

	async def end( self ):
		if self.process:
			end_all( self.folder )
			await self.process.wait()
			shutil.rmtree( self.folder , ignore_errors=True )
		self.process = self.folder = self.who = None

	async def watch( self ):
		while True:
			await asyncio.sleep( 30 )
			async with self.lock:
				if self.process and time.monotonic() - self.used > self.IDLE:
					await self.end()

	async def start( self , who , job ):
		self.folder = tempfile.mkdtemp( prefix="live-" , dir="/tmp" )
		self.who = who
		self.process = await asyncio.create_subprocess_exec(
			sys.executable , "-m" , "worker.live" , json.dumps( { "accept_language": job.get( "accept_language" ) } ) ,
			stdin=asyncio.subprocess.PIPE , stdout=asyncio.subprocess.PIPE , limit=64 * 1024 * 1024 , cwd=self.folder ,
			env=environment( self.folder ) ,
		)

	async def ask( self , job ):
		who , action = str( job.pop( "who" , "" ) ) , job.get( "action" )
		async with self.lock:
			if self.process and self.process.returncode is not None:
				await self.end()
			if self.process and self.who != who:
				return { "error": "another account is using the live browser" , "code": "busy" }
			if action == "close":
				await self.end()
				return { "closed": True }
			if not self.process:
				if action != "goto":
					return { "error": "the live browser is not open" , "code": "closed" }
				await self.start( who , job )
			self.used = time.monotonic()
			try:
				self.process.stdin.write( json.dumps( job ).encode() + b"\n" )
				await self.process.stdin.drain()
				line = await asyncio.wait_for( self.process.stdout.readline() , 75 )
				return json.loads( line )
			except ( asyncio.TimeoutError , ValueError , OSError ):
				await self.end()
				return { "error": "the live browser stopped answering and was closed" , "code": "closed" }


LIVE = Live()
TASKS = Tasks( OPTIONS.tasks_folder , OPTIONS.tasks_at_once , environment , end_all )


def is_ours( request ):
	given = request.headers.get( "authorization" , "" ).removeprefix( "Bearer " )
	return hmac.compare_digest( given.encode() , TOKEN.encode() )


async def read( request ):
	if not is_ours( request ):
		return JSONResponse( { "error": "not allowed" } , 401 )
	job = await request.json()
	if job.get( "method" ) not in { **METHODS , **DOCUMENTS }:
		return JSONResponse( { "error": "there is no such method" } , 400 )
	if job[ "method" ] in METHODS and not str( job.get( "url" ) ).startswith( ( "http://" , "https://" ) ):
		return JSONResponse( { "error": "url must start with http:// or https://" } , 400 )
	async with TURNS:
		return JSONResponse( await run( job ) )


async def live( request ):
	"""The browser a person or an agent drives by hand (worker/live.py)."""
	if not is_ours( request ):
		return JSONResponse( { "error": "not allowed" } , 401 )
	return JSONResponse( await LIVE.ask( await request.json() ) )


async def task( request ):
	if not is_ours( request ):
		return JSONResponse( { "error": "not allowed" } , 401 )
	given , action = await request.json() , request.path_params[ "action" ]
	if action == "start" and given.get( "kind" ) in KINDS:
		return JSONResponse( TASKS.start( given ) )
	if action == "look":
		return JSONResponse( TASKS.look( given.get( "id" ) ) )
	if action == "end":
		return JSONResponse( await TASKS.end( given.get( "id" ) ) )
	found = TASKS.file( given.get( "id" ) , given.get( "name" ) ) if action == "file" else None
	return FileResponse( found ) if found else JSONResponse( { "error": "there is no such thing" } , 404 )


async def health( request ):
	return JSONResponse( { "ok": True , "methods": list( METHODS ) , "chrome_sandbox": chrome.SANDBOX } )


@asynccontextmanager
async def lifespan( app ):
	watch = asyncio.create_task( LIVE.watch() )
	yield
	watch.cancel()
	await LIVE.end()
	await TASKS.end_everything()


app = Starlette( routes=[ Route( "/read" , read , methods=[ "POST" ] ) , Route( "/live" , live , methods=[ "POST" ] ) , Route( "/tasks/{action}" , task , methods=[ "POST" ] ) , Route( "/health" , health ) ] , lifespan=lifespan )
uvicorn.run( app , host=OPTIONS.host , port=OPTIONS.port , log_level="warning" )
