"""Reads one page in a process of its own, so a browser that hangs or crashes
can be ended with everything it started. The job is JSON on stdin, the answer
JSON in the file named by the first argument."""

import importlib
import json
import os
import sys
import time
import traceback

from worker.methods import DOCUMENTS , METHODS
from worker.proxy import PORT


class Job:
    def __init__( self , given , seconds ):
        self.url = given.get( "url" ) or ""
        self.body = given.get( "body" ) or ""
        self.language = given.get( "accept_language" ) or "en-US,en;q=0.8"
        self.locale = self.language.split( "," )[ 0 ].strip() or "en-US"
        self.max_bytes = int( given.get( "max_bytes" ) or 8_000_000 )
        self.deadline = time.monotonic() + seconds - 5
        self.proxy = f"http://127.0.0.1:{PORT}"
        self.folder = os.environ[ "HOME" ]

    def left( self ):
        return max( 1.0 , self.deadline - time.monotonic() )


def main():
    given = json.load( sys.stdin )
    module , variant , seconds = { **METHODS , **DOCUMENTS }[ given[ "method" ] ]
    job = Job( given , seconds )
    job.variant = variant
    try:
        answer = importlib.import_module( f"worker.engines.{module}" ).read( job )
    except Exception as err:
        traceback.print_exc()
        answer = { "error": f"{type( err ).__name__}: {str( err ).splitlines()[ 0 ][ :300 ] if str( err ) else ''}" }
    with open( sys.argv[ 1 ] , "w" , encoding="utf-8" ) as out:
        json.dump( answer , out )
    os._exit( 0 )


main()
