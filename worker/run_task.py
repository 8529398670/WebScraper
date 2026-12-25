"""One task (worker/tasks.py) in a process of its own. The task is JSON on
stdin. How far it is goes in progress.json, what came of it in result.json,
and the files it made are the ones in the current folder."""

import importlib
import json
import os
import pathlib
import subprocess
import sys
import time
import traceback

from worker.proxy import ADDRESS
from worker.tasks import KINDS


class Failed( Exception ):
	"""What the person is told, in place of a tool's own words."""


class Task:
	def __init__( self , given ):
		self.given = given
		self.home = pathlib.Path( os.environ[ "HOME" ] )
		self.folder = str( self.home )
		self.files = self.home / "files"
		self.proxy = ADDRESS
		self.url = given.get( "url" ) or ""
		self.user_agent = given.get( "user_agent" ) or "Mozilla/5.0 (compatible)"
		self.language = given.get( "accept_language" ) or "en-US,en;q=0.8"
		self.locale = self.language.split( "," )[ 0 ].strip() or "en-US"
		self.max_bytes = int( given.get( "max_bytes" ) or 100_000_000 )
		self.notes = []
		self.told = 0.0

	def progress( self , done , total=None , note="" , now=False ):
		if now or time.monotonic() - self.told > 1:
			self.told = time.monotonic()
			self.write( "progress.json" , { "done": done , "total": total , "note": note[ :300 ] } )

	def write( self , name , value ):
		part = self.home / f"{name}.part"
		part.write_text( json.dumps( value ) , "utf-8" )
		part.replace( self.home / name )

	def use_proxy( self ):
		"""For tools and libraries that find their proxy in the environment."""
		for name in ( "http_proxy" , "https_proxy" , "HTTP_PROXY" , "HTTPS_PROXY" ):
			os.environ[ name ] = self.proxy

	def tool( self , command , on_line=None , ok=( 0 , ) , in_environment=True ):
		"""Runs a command-line tool to its end. `in_environment`: it finds the proxy there."""
		if in_environment:
			self.use_proxy()
		process = subprocess.Popen( command , stdout=subprocess.PIPE , stderr=subprocess.STDOUT , text=True , errors="replace" )
		last = []
		for line in process.stdout:
			line = line.strip()
			if line:
				last = [ *last[ -19: ] , line ]
				if on_line:
					on_line( line )
		if process.wait() not in ok:
			print( command[ 0 ] , *last , sep="\n" , file=sys.stderr )
			said = next( ( line for line in reversed( last ) if "error" in line.lower() ) , last[ -1 ] if last else "it failed" )
			raise Failed( f"{command[ 0 ]}: {said[ :300 ]}" )


def main():
	task = Task( json.load( sys.stdin ) )
	try:
		module = importlib.import_module( f"worker.jobs.{KINDS[ task.given[ 'kind' ] ][ 0 ]}" )
		result = { "text": module.run( task ) or "" }
	except Failed as err:
		result = { "error": str( err ) }
	except Exception as err:
		traceback.print_exc()
		result = { "error": f"{type( err ).__name__}: {( str( err ).splitlines() or [ '' ] )[ 0 ][ :300 ]}" }
	task.write( "result.json" , { **result , "notes": task.notes } )
	os._exit( 0 )


if __name__ == "__main__":
	# The jobs import Failed from this module by name, so there must be one of it.
	sys.modules[ "worker.run_task" ] = sys.modules[ "__main__" ]
	main()
