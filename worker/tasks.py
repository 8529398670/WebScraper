"""Work that takes longer than a request: crawls, downloads, saved pages and
the AI drivers. Each task is a process with a folder of its own. The server
asks how it is going, takes its files, and then ends it.
"""

import asyncio
import json
import pathlib
import secrets
import shutil
import sys
import time

# kind: ( module in worker/jobs , seconds it may take )
KINDS = {
	"crawl": ( "crawl" , 60 * 60 ) ,
	"browser_crawl": ( "browser_crawl" , 60 * 60 ) ,
	"mirror": ( "mirror" , 60 * 60 ) ,
	"file": ( "download" , 60 * 60 ) ,
	"video": ( "video" , 60 * 60 ) ,
	"page": ( "singlefile" , 4 * 60 ) ,
	"ask": ( "drivers" , 30 * 60 ) ,
}
# Kinds with a Python environment of their own (docker/Dockerfile.worker).
PYTHONS = { "browser_crawl": "/opt/crawlee/bin/python" }
# A finished task nobody has asked about for this long is removed.
FORGET = 60 * 60


def size_of( folder ):
	total = 0
	for entry in pathlib.Path( folder ).rglob( "*" ):
		try:
			total += entry.lstat().st_size
		except OSError:
			pass
	return total


def read( folder , name ):
	try:
		return json.loads( ( folder / name ).read_text( "utf-8" ) )
	except ( OSError , ValueError ):
		return {}


def files_of( folder ):
	return [ entry for entry in sorted( ( folder / "files" ).iterdir() ) if entry.is_file() and not entry.is_symlink() ]


class Tasks:
	def __init__( self , folder , at_once , environment , end_all ):
		self.root = pathlib.Path( folder )
		self.turns = asyncio.Semaphore( at_once )
		self.environment , self.end_all = environment , end_all
		self.all = {}
		# What a stopped container left. Nobody can ask for it any more.
		for entry in self.root.glob( "task-*" ):
			shutil.rmtree( entry , ignore_errors=True )

	def start( self , given ):
		name = secrets.token_hex( 12 )
		folder = self.root / f"task-{name}"
		( folder / "files" ).mkdir( parents=True )
		task = self.all[ name ] = { "folder": folder , "state": "waiting" , "error": "" , "seen": time.monotonic() }
		task[ "work" ] = asyncio.create_task( self.run( name , task , given ) )
		return { "id": name }

	async def run( self , name , task , given ):
		async with self.turns:
			task[ "state" ] = "running"
			problem = await self.work( task[ "folder" ] , given )
		result = read( task[ "folder" ] , "result.json" )
		task[ "error" ] = problem or result.get( "error" , "" if result else "the tool stopped without an answer" )
		task[ "state" ] = "failed" if task[ "error" ] else "done"
		while time.monotonic() - task[ "seen" ] < FORGET:
			await asyncio.sleep( 60 )
		self.all.pop( name , None )
		await asyncio.to_thread( shutil.rmtree , task[ "folder" ] , True )

	async def work( self , folder , given ):
		"""Runs the tool, and answers why it was stopped if it was."""
		process = await asyncio.create_subprocess_exec(
			PYTHONS.get( given[ "kind" ] , sys.executable ) , "-m" , "worker.run_task" ,
			stdin=asyncio.subprocess.PIPE , stdout=sys.stderr , cwd=folder / "files" ,
			env=self.environment( str( folder ) ) ,
		)
		# Some tools have no limit of their own. A video is on the disk twice
		# while its picture and sound are joined.
		most = int( given.get( "max_bytes" ) or 100_000_000 ) * 2.2
		end = time.monotonic() + KINDS[ given[ "kind" ] ][ 1 ]
		try:
			process.stdin.write( json.dumps( given ).encode() )
			process.stdin.close()
			while process.returncode is None:
				try:
					await asyncio.wait_for( process.wait() , 2 )
				except asyncio.TimeoutError:
					if time.monotonic() > end:
						return "stopped, because it took too long"
					if await asyncio.to_thread( size_of , folder ) > most:
						return "stopped, because it is larger than one stored file may be"
			return ""
		finally:
			self.end_all( str( folder ) )
			await process.wait()

	def look( self , name ):
		task = self.all.get( name )
		if not task:
			return { "state": "gone" }
		task[ "seen" ] = time.monotonic()
		said = { "state": task[ "state" ] , "error": task[ "error" ] , **read( task[ "folder" ] , "progress.json" ) }
		if task[ "state" ] in ( "done" , "failed" ):
			result = read( task[ "folder" ] , "result.json" )
			said.update( text=result.get( "text" , "" ) , notes=result.get( "notes" , [] ) )
			said[ "files" ] = [ { "name": entry.name , "size": entry.stat().st_size } for entry in files_of( task[ "folder" ] ) ]
		return said

	def file( self , name , wanted ):
		task = self.all.get( name )
		if not task or task[ "state" ] not in ( "done" , "failed" ):
			return None
		return next( ( entry for entry in files_of( task[ "folder" ] ) if entry.name == wanted ) , None )

	async def end( self , name ):
		task = self.all.pop( name , None )
		if task:
			task[ "work" ].cancel()
			await asyncio.gather( task[ "work" ] , return_exceptions=True )
			await asyncio.to_thread( shutil.rmtree , task[ "folder" ] , True )
		return { "ended": bool( task ) }

	async def end_everything( self ):
		for name in [ *self.all ]:
			await self.end( name )
