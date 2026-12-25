"""What the drivers share. Only the standard library: each driver has its own
environment, and none has the worker's packages."""

import asyncio
import json
import os
import pathlib
import subprocess
import sys
import time
import traceback

# What a library prints must not land among the answers.
OUT = os.fdopen( os.dup( 1 ) , "w" )
os.dup2( 2 , 1 )


def say( **what ):
	OUT.write( json.dumps( what ) + "\n" )
	OUT.flush()


class Chrome:
	"""Google Chrome on the task's screen, for a driver to connect to."""

	def __init__( self , job ):
		self.job = job

	def __enter__( self ):
		profile = pathlib.Path( self.job[ "folder" ] , "profile" )
		told = profile / "DevToolsActivePort"
		self.process = subprocess.Popen(
			[
				self.job[ "chrome" ] , *self.job[ "flags" ] , f"--proxy-server={self.job[ 'proxy' ]}" , f"--user-data-dir={profile}" ,
				f"--lang={self.job[ 'locale' ]}" , "--remote-debugging-port=0" , "--no-first-run" , "--no-default-browser-check" ,
				"--window-position=0,0" , "--window-size=1366,900" , self.job[ "url" ] or "about:blank" ,
			] ,
			stdout=subprocess.DEVNULL , stderr=subprocess.DEVNULL ,
		)
		for _ in range( 80 ):
			if told.exists() and told.read_text().count( "\n" ):
				return f"http://127.0.0.1:{told.read_text().split()[ 0 ]}"
			time.sleep( 0.25 )
		raise RuntimeError( "Chrome did not start" )

	def __exit__( self , *_ ):
		self.process.terminate()


def begin( work ):
	"""Reads the job and runs `work( job )`, which answers the text."""
	job = json.load( sys.stdin )
	say( step=0 , note="starting" )
	try:
		said = asyncio.run( asyncio.wait_for( work( job ) , job[ "seconds" ] ) )
		say( **( said if isinstance( said , dict ) else { "answer": said } ) )
	except asyncio.TimeoutError:
		say( error="stopped, because it took too long" )
	except Exception as err:
		traceback.print_exc()
		say( error=f"{type( err ).__name__}: {( str( err ).splitlines() or [ '' ] )[ 0 ][ :300 ]}" )
	os._exit( 0 )
