"""Puppeteer: real Chrome, driven from Node (puppeteer.js). What is done with
the page once it is open is the same as for every other browser."""

import json
import pathlib
import subprocess
import time

from worker import chrome , page as pages


def read( job ):
	given = {
		"url": job.url , "proxy": job.proxy , "locale": job.locale , "timeout": round( min( 40 , job.left() ) * 1000 ) ,
		"chrome": chrome.PATH , "flags": chrome.FLAGS , "sandbox": chrome.SANDBOX , "profile": f"{job.folder}/profile" ,
	}
	with chrome.display():
		node = subprocess.Popen(
			[ "node" , str( pathlib.Path( __file__ ).with_suffix( ".js" ) ) , json.dumps( given ) ] ,
			stdin=subprocess.PIPE , stdout=subprocess.PIPE , text=True , encoding="utf-8" ,
		)

		def hear():
			line = node.stdout.readline()
			said = json.loads( line ) if line else { "error": "the browser stopped" }
			if "error" in said:
				raise RuntimeError( said[ "error" ] )
			return said

		def evaluate( code ):
			node.stdin.write( json.dumps( code ) + "\n" )
			node.stdin.flush()
			return hear().get( "value" )

		status = hear()[ "status" ]
		answer = pages.finish( evaluate , time.sleep , job )
		answer[ "status" ] = status
		node.stdin.close()
		try:
			node.wait( 5 )
		except subprocess.TimeoutExpired:
			pass  # the worker ends what is left of a job
		return answer
