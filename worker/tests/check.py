"""Reads our own test site with every method. Run by scripts/worker_test.sh.

usage: check.py <worker url> <token file> <site url> [method, task or live ...]
"""

import base64
import html
import json
import re
import sys
import time
import urllib.error
import urllib.request
import zipfile
from io import BytesIO
from concurrent.futures import ThreadPoolExecutor

WORKER , TOKEN , SITE = sys.argv[ 1 ] , open( sys.argv[ 2 ] ).read().strip() , sys.argv[ 3 ]
BROWSERS = "lightpanda playwright playwright_firefox playwright_webkit patchright camoucat nodriver zendriver puppeteer seleniumbase desktop".split()


def ask( method , path ):
	job = json.dumps( { "method": method , "url": SITE + path } ).encode()
	sent = urllib.request.Request( WORKER + "/read" , job , { "Authorization": "Bearer " + TOKEN , "Content-Type": "application/json" } )
	began = time.monotonic()
	answer = json.load( urllib.request.urlopen( sent , timeout=600 ) )
	text = answer.get( "html" ) or base64.b64decode( answer.get( "body" ) or "" ).decode( "utf-8" , "replace" )
	text = re.sub( r"(?s)<script.*?</script>|<style.*?</style>" , " " , text )
	return answer , html.unescape( re.sub( r"<[^>]+>" , " " , text ) ) , time.monotonic() - began


def words( *wanted ):
	return lambda text: [ word for word in wanted if word not in text ]


def squeezed( *wanted ):
	return lambda text: [ word for word in wanted if word not in " ".join( text.split() ) ]


CASES = [ ( "curl_cffi" , "/refuse" , words( "marker-plain" ) ) ]
for browser in BROWSERS:
	CASES += [ ( browser , "/script" , words( "marker-script" ) ) ]
	# Lightpanda says what it is, and does not scroll.
	if browser != "lightpanda":
		CASES += [ ( browser , "/refuse" , words( "marker-plain" ) ) , ( browser , "/lazy" , words( *( f"marker-lazy-{n}" for n in range( 1 , 13 ) ) ) ) , ( browser , "/shadow" , words( "marker-shadow" ) ) ]
CASES += [
	( "ocr" , "/canvas" , squeezed( *( f"line number {n} about" for n in range( 1 , 61 ) ) ) ) ,
	( "ocr" , "/wide" , squeezed( *( f"Row {r} column {c}" for r in range( 1 , 9 ) for c in range( 1 , 13 ) ) ) ) ,
]
only = set( sys.argv[ 4: ] )


def tasks( action , **job ):
	sent = urllib.request.Request( f"{WORKER}/tasks/{action}" , json.dumps( job ).encode() , { "Authorization": "Bearer " + TOKEN } )
	with urllib.request.urlopen( sent , timeout=60 ) as reply:
		return reply.read()


def all_of( data , *wanted ):
	return "" if all( word.encode() in data for word in wanted ) else f"not all of {wanted} are in it"


def crawled( data , said ):
	pages = [ json.loads( line )[ "url" ] for line in data.splitlines() ]
	if len( pages ) != 6 or any( "secret" in page or "plain" in page for page in pages ):
		return f"it read {pages}"
	return all_of( data , *( f"marker-doc-{n}" for n in range( 5 ) ) ) or ( "" if "robots.txt" in str( said[ "notes" ] ) else "it did not say what it left out" )


def browser_crawled( data , said ):
	pages = sorted( json.loads( line )[ "url" ].removeprefix( SITE ) for line in data.splitlines() )
	if pages != [ "/app/" , "/app/1" , "/app/2" , "/app/3" ]:
		return f"it read {pages}"
	return all_of( data , *( f"marker-app-{n}</p>" for n in range( 4 ) ) ) or ( "" if "robots.txt" in str( said[ "notes" ] ) else "it did not say what it left out" )


def copied( data , said ):
	names = zipfile.ZipFile( BytesIO( data ) ).namelist()
	return "" if any( "docs/4" in name for name in names ) and any( name.endswith( "dot.png" ) for name in names ) else f"it copied {names}"


def driven( data , said ):
	return all_of( data , "marker-answer" ) or ( "" if "marker-answer" in said[ "text" ] else "no answer in the text" )


# name: ( job , what is wrong with the file )
TASKS = {
	"crawl": ( { "kind": "crawl" , "url": SITE + "/docs/" , "under": "/docs/" , "max_pages": 50 } , crawled ) ,
	"browser_crawl": ( { "kind": "browser_crawl" , "url": SITE + "/app/" , "under": "/app/" , "max_pages": 50 } , browser_crawled ) ,
	"browser_crawl limits": ( { "kind": "browser_crawl" , "url": SITE + "/app/" , "under": "/app/" , "max_pages": 2 } , lambda data , said: "" if len( data.splitlines() ) == 2 and "it stopped at 2" in str( said[ "notes" ] ) else f"{len( data.splitlines() )} pages, {said[ 'notes' ]}" ) ,
	"mirror": ( { "kind": "mirror" , "url": SITE.removesuffix( ":8000" ) + "/docs/" } , copied ) ,
	"file": ( { "kind": "file" , "url": SITE + "/file.bin" } , lambda data , said: "" if data == bytes( range( 250 ) ) * 12_000 else f"{len( data )} bytes came" ) ,
	"video": ( { "kind": "video" , "url": SITE + "/video" , "want": "video" } , lambda data , said: "" if data[ 4:8 ] == b"ftyp" else "not a video" ) ,
	"audio": ( { "kind": "video" , "url": SITE + "/video" , "want": "audio" } , lambda data , said: "" if data[ 4:8 ] == b"ftyp" else "not a sound" ) ,
	"words": ( { "kind": "video" , "url": SITE + "/video" , "want": "words" } , lambda data , said: all_of( data , "The ferry leaves" , "marker-words" ) ) ,
	"page": ( { "kind": "page" , "url": SITE + "/script" } , lambda data , said: all_of( data , "marker-script" ) ) ,
	**{ name: ( { "kind": "ask" , "driver": name , "url": SITE + "/plain" , "task": "When does the ferry leave?" , "model": "claude-test" , "max_steps": 5 } , driven ) for name in ( "browser_use" , "stagehand" , "skyvern" ) } ,
	# Each of these must fail.
	**{ f"private {name}": ( { "kind": name , "url": "http://127.0.0.1/health" if name == "mirror" else "http://127.0.0.1:8100/health" , "max_pages": 5 } , None ) for name in ( "crawl" , "browser_crawl" , "mirror" , "file" , "video" ) } ,
}


def task( name ):
	job , wrong = TASKS[ name ]
	began = time.monotonic()
	made = json.loads( tasks( "start" , **job ) )[ "id" ]
	while ( said := json.loads( tasks( "look" , id=made ) ) )[ "state" ] in ( "waiting" , "running" ):
		time.sleep( 0.5 )
	if wrong:
		problem = said[ "error" ] or ( "" if len( said[ "files" ] ) == 1 else f"it made {said[ 'files' ]}" )
		problem = problem or wrong( tasks( "file" , id=made , name=said[ "files" ][ 0 ][ "name" ] ) , said )
	else:
		problem = "" if said[ "state" ] == "failed" else "a private address was read"
	tasks( "end" , id=made )
	if json.loads( tasks( "look" , id=made ) )[ "state" ] != "gone":
		problem = problem or "it was not removed"
	print( f"{'FAIL' if problem else 'ok  '} task {name:21} {time.monotonic() - began:9.1f} s  {problem}" , flush=True )
	return not problem


def one( case ):
	method , path , missing = case
	answer , text , took = ask( method , path )
	gone = missing( text )
	problem = answer.get( "error" ) or ( f"missing {len( gone )}: {gone[ :3 ]}" if gone else "" )
	print( f"{'FAIL' if problem else 'ok  '} {method:19} {path:9} {took:5.1f} s  {problem}" , flush=True )
	return not problem


def private( method ):
	answer , text , _ = ask( method , "/inside" )
	leaked = "chrome_sandbox" in text
	print( f"{'FAIL' if leaked else 'ok  '} {method:19} private address {'was read' if leaked else 'refused'}" , flush=True )
	return not leaked


def live( **job ):
	sent = urllib.request.Request( WORKER + "/live" , json.dumps( { "who": "check" , **job } ).encode() , { "Authorization": "Bearer " + TOKEN } )
	with urllib.request.urlopen( sent , timeout=90 ) as reply:
		return json.load( reply )


def live_browser():
	"""The live browser goes to the end of a page that grows, takes a picture of
	all of it, and runs scripts."""
	live( action="goto" , url=SITE + "/lazy" )
	checks = {
		"bottom": lambda: "marker-lazy-12" in live( action="bottom" )[ "text" ] ,
		"top": lambda: live( action="top" )[ "at" ] == 0 ,
		"capture": lambda: ( said := live( action="capture" ) )[ "is_whole" ] and said[ "height" ] > 12 * 700 and base64.b64decode( said[ "picture" ] )[ :2 ] == b"\xff\xd8" ,
		"run": lambda: live( action="run" , code="const many = n; await many" )[ "result" ] == "12" ,
		"run throws": lambda: live( action="run" , code="throw new Error( 'marker' )" )[ "threw" ] ,
		"run without end": lambda: live( action="run" , code="await new Promise( () => {} )" )[ "threw" ] and live( action="look" ).get( "url" ) == SITE + "/lazy" ,
	}
	results = []
	for name , is_right in checks.items():
		began = time.monotonic()
		try:
			problem = "" if is_right() else "a wrong answer"
		except Exception as err:
			problem = repr( err )
		results.append( not problem )
		print( f"{'FAIL' if problem else 'ok  '} live {name:21} {time.monotonic() - began:9.1f} s  {problem}" , flush=True )
	live( action="close" )
	return results


chosen = [ case for case in CASES if not only or case[ 0 ] in only ]
with ThreadPoolExecutor( 3 ) as pool:
	results = [ *pool.map( one , chosen ) , *pool.map( private , [ name for name in [ "curl_cffi" , *BROWSERS , "ocr" ] if not only or name in only ] ) ]
with ThreadPoolExecutor( 2 ) as pool:
	results += pool.map( task , [ name for name in TASKS if not only or name in only or name.split()[ 0 ] in only ] )
if not only or "live" in only:
	results += live_browser()
print( f"{sum( results )} of {len( results )} passed" )
sys.exit( not all( results ) )
