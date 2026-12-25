"""A real Chrome window that stays open between requests, driven with the
operating system's mouse and keyboard.

It reads one JSON command a line on stdin and answers one JSON line on stdout.
A person uses it from the app's Browser screen, to answer a CAPTCHA or sign in;
an agent uses it to do something that takes several steps.
"""

import base64
import io
import json
import os
import subprocess
import sys
import time
import traceback

from PIL import Image
from playwright.sync_api import Error as PlaywrightError

from worker import page as pages
from worker.engines import desktop , ocr
from worker.proxy import ADDRESS

# Taller than this a picture is cut. A JPEG can be at most 65,535 pixels tall.
MAX_PICTURE = 60_000
# A script's answer longer than this is cut.
MAX_RESULT = 100_000
RUN_SECONDS = 20

KEYS = {
	"enter": "Return" , "tab": "Tab" , "escape": "Escape" , "backspace": "BackSpace" , "delete": "Delete" ,
	"up": "Up" , "down": "Down" , "left": "Left" , "right": "Right" , "page_up": "Prior" , "page_down": "Next" ,
	"home": "Home" , "end": "End" , "space": "space" , "select_all": "ctrl+a" ,
}

LOOK = """() => {
	const wanted = "a[href] , button , input , select , textarea , summary , iframe , [role=button] , [role=link] , [role=checkbox] , [role=tab] , [role=menuitem] , [contenteditable=true]";
	const elements = [];
	for ( const one of document.querySelectorAll( wanted ) ) {
		const box = one.getBoundingClientRect();
		const x = box.left + box.width / 2 , y = box.top + box.height / 2;
		if ( box.width < 4 || box.height < 4 || x < 0 || y < 0 || x > innerWidth || y > innerHeight ) continue;
		const on_top = document.elementFromPoint( x , y );
		if ( !on_top || !( one.contains( on_top ) || on_top.contains( one ) ) ) continue;
		const is_secret = one.type === "password";
		const said = one.getAttribute( "aria-label" ) || one.innerText || one.placeholder || one.title || one.name || one.alt || "";
		elements.push( {
			kind: one.getAttribute( "role" ) || ( one.tagName === "INPUT" ? `input ${one.type}` : one.tagName.toLowerCase() ),
			text: said.trim().replace( /\\s+/g , " " ).slice( 0 , 120 ),
			value: is_secret ? "" : String( one.value ?? "" ).slice( 0 , 120 ),
			x: Math.round( x ) , y: Math.round( y ),
		} );
		if ( elements.length === 120 ) break;
	}
	const seen = [];
	const walker = document.createTreeWalker( document.body || document , NodeFilter.SHOW_TEXT );
	let length = 0;
	while ( walker.nextNode() && length < 6000 ) {
		const text = walker.currentNode.textContent.trim();
		const above = walker.currentNode.parentElement;
		if ( !text || !above || /^(SCRIPT|STYLE|NOSCRIPT)$/.test( above.tagName ) ) continue;
		const box = above.getBoundingClientRect();
		if ( box.bottom > 0 && box.top < innerHeight && box.width > 0 ) { seen.push( text.replace( /\\s+/g , " " ) ); length += text.length; }
	}
	return {
		url: location.href , title: document.title , text: seen.join( "\\n" ).slice( 0 , 6000 ) , elements,
		width: innerWidth , height: innerHeight , at: Math.round( scrollY ) , full_height: document.documentElement.scrollHeight,
	};
}"""

# Where the page's corner is on the screen.
CORNER = "() => [ screenX + Math.round( ( outerWidth - innerWidth ) / 2 ) , screenY + outerHeight - innerHeight ]"


# Goes to one end of what ocr.FIND_BOX found.
END = """( up ) => {
	window.__box.scrollTo( { top: up ? 0 : window.__box.scrollHeight , behavior: "instant" } );
	return [ window.__box.scrollTop , window.__box.scrollHeight ];
}"""

STEP = """() => {
	window.__box.scrollBy( { top: Math.round( window.__box.clientHeight * 0.85 ) , behavior: "instant" } );
	return [ window.__box.scrollTop , window.__box.scrollHeight ];
}"""

# Bars that stay in place would be in every tile. After the first one they are
# hidden, but never what holds the box itself. SHOW_BARS puts them back.
HIDE_BARS = """( is_first ) => {
	window.__bars ??= [];
	const set = ( one , name , value ) => {
		window.__bars.push( [ one , name , one.style.getPropertyValue( name ) , one.style.getPropertyPriority( name ) ] );
		one.style.setProperty( name , value , "important" );
	};
	for ( const one of document.querySelectorAll( "body *" ) ) {
		if ( one.contains( window.__box ) ) continue;
		const style = getComputedStyle( one );
		if ( style.position === "sticky" ) set( one , "position" , "static" );
		if ( style.position !== "fixed" || style.visibility === "hidden" ) continue;
		if ( !is_first || one.getBoundingClientRect().top > innerHeight / 2 ) set( one , "visibility" , "hidden" );
	}
}"""

SHOW_BARS = """() => {
	for ( const [ one , name , value , priority ] of ( window.__bars ?? [] ).reverse() ) one.style.setProperty( name , value , priority );
	delete window.__bars;
}"""

# What a script came to, as text. It is called on the value itself, in the page.
# A promise is waited for.
RESULT = """async function( seconds ) {
	const as_text = ( value ) => {
		if ( value instanceof Error ) return value.stack || String( value );
		if ( value instanceof Node ) return value.outerHTML ?? value.textContent ?? String( value );
		if ( typeof value === "bigint" ) return `${value}n`;
		if ( value === null || typeof value !== "object" ) return String( value );
		const plain = ( one ) => one instanceof Node ? one.outerHTML ?? one.textContent : one;
		const is_list = value instanceof Map || value instanceof Set || value instanceof NodeList || value instanceof HTMLCollection || Array.isArray( value );
		try { return JSON.stringify( is_list ? [ ...value ].map( plain ) : value , null , 2 ) ?? String( value ); } catch { return String( value ); }
	};
	let timer;
	const late = new Promise( ( _ , fail ) => { timer = setTimeout( () => fail( `it did not finish in ${seconds} seconds` ) , seconds * 1000 ); } );
	try {
		return { text: as_text( await Promise.race( [ this , late ] ) ) , threw: false };
	} catch ( error ) {
		return { text: as_text( error ) , threw: true };
	} finally {
		clearTimeout( timer );
	}
}"""


class Job:
	def __init__( self , given ):
		self.language = given.get( "accept_language" ) or "en-US"
		self.locale = self.language.split( "," )[ 0 ].strip() or "en-US"
		self.proxy = ADDRESS
		self.folder = os.environ[ "HOME" ]
		self.deadline = 0.0


def pointer( page , x , y ):
	left , top = page.evaluate( CORNER )
	desktop.xdotool( "mousemove" , left + int( x ) , top + int( y ) )
	time.sleep( 0.08 )


def to_bottom( page , seconds ):
	"""Goes down a screen at a time, so what loads as it is reached is loaded.
	A page that never ends is left where the time ran out. Answers whether the
	end was reached."""
	page.evaluate( ocr.FIND_BOX )
	deadline , last , still = time.monotonic() + seconds , None , 0
	while time.monotonic() < deadline:
		now = page.evaluate( STEP )
		still = still + 1 if now == last else 0
		if still == 4:
			return True
		last = now
		time.sleep( 0.3 if still else 0.12 )
	page.evaluate( END , False )
	return False


def capture( page ):
	"""The whole page as one JPEG, put together from a picture of each screen.
	Afterwards the page is where it was."""
	page.evaluate( ocr.FIND_BOX )
	was = page.evaluate( "() => window.__box.scrollTop" )
	is_whole = to_bottom( page , 15 )
	page.evaluate( END , True )
	time.sleep( 0.3 )
	box = page.evaluate( ocr.FIND_BOX )
	wide , tall = int( box[ "width" ] ) , int( box[ "height" ] )
	full = min( int( box[ "full_height" ] ) , MAX_PICTURE )
	whole , done , deadline = Image.new( "RGB" , ( wide , full ) , "white" ) , 0 , time.monotonic() + 35
	try:
		while done < full and time.monotonic() < deadline:
			at = int( page.evaluate( ocr.MOVE , [ 0 , done ] )[ 1 ] )
			page.evaluate( HIDE_BARS , done == 0 )
			time.sleep( 0.12 )
			tile = ocr.picture( page , { **box , "width": wide , "height": tall } )
			whole.paste( tile , ( 0 , at ) )
			if at + tall <= done:
				break
			done = at + tall
	finally:
		page.evaluate( SHOW_BARS )
		page.evaluate( ocr.MOVE , [ 0 , was ] )
	if done < full:
		whole = whole.crop( ( 0 , 0 , wide , max( done , 1 ) ) )
	out = io.BytesIO()
	whole.save( out , "JPEG" , quality=85 , optimize=True )
	return {
		"url": page.url , "title": page.title() , "picture": base64.b64encode( out.getvalue() ).decode() ,
		"width": whole.width , "height": whole.height ,
		"is_whole": is_whole and done >= full and box[ "full_height" ] <= MAX_PICTURE ,
	}


def run( page , code ):
	"""Runs a script as the browser's own console does: the last value is the
	answer, and await works. Answers its text and whether it threw."""
	console = page.context.new_cdp_session( page )
	late = f"it did not finish in {RUN_SECONDS} seconds"
	began = time.monotonic()
	# The browser stops a script that is busy for too long, but waits for an
	# await without end. Only letting go of the session ends that wait, and
	# Playwright offers no time limit for it, so this reaches inside.
	loop = console._loop
	timer = loop.call_later( RUN_SECONDS + 2 , lambda: loop.create_task( console._impl_obj.detach() ) )
	try:
		said = console.send( "Runtime.evaluate" , { "expression": code , "replMode": True , "awaitPromise": True , "userGesture": True , "timeout": RUN_SECONDS * 1000 } )
		if "exceptionDetails" in said:
			wrong = said[ "exceptionDetails" ]
			thrown = wrong.get( "exception" , {} )
			return str( thrown.get( "description" ) or thrown.get( "value" ) or wrong.get( "text" ) ) , True
		value = said[ "result" ]
		if "objectId" not in value:
			if value[ "type" ] == "string":
				return value[ "value" ] , False
			return value.get( "description" ) or value.get( "unserializableValue" ) or ( json.dumps( value[ "value" ] ) if "value" in value else value[ "type" ] ) , False
		came = console.send( "Runtime.callFunctionOn" , {
			"objectId": value[ "objectId" ] , "functionDeclaration": RESULT , "arguments": [ { "value": RUN_SECONDS } ] ,
			"awaitPromise": True , "returnByValue": True ,
		} )[ "result" ][ "value" ]
		return came[ "text" ] , came[ "threw" ]
	except PlaywrightError:
		if time.monotonic() - began > RUN_SECONDS - 1:
			return late , True
		return "the page changed before the script gave a result" , False
	finally:
		timer.cancel()
		try:
			console.detach()
		except PlaywrightError:  # already let go, or the script closed the page
			pass


def act( page , given ):
	action = given[ "action" ]
	if action == "goto":
		page.goto( given[ "url" ] , wait_until="domcontentloaded" , timeout=40_000 )
	elif action == "click":
		pointer( page , given[ "x" ] , given[ "y" ] )
		desktop.xdotool( "click" , 1 )
	elif action == "scroll":
		size = page.evaluate( "() => [ innerWidth , innerHeight ]" )
		pointer( page , given.get( "x" , size[ 0 ] // 2 ) , given.get( "y" , size[ 1 ] // 2 ) )
		for _ in range( 6 ):
			desktop.xdotool( "click" , 4 if given.get( "up" ) else 5 )
			time.sleep( 0.04 )
	elif action == "top":
		page.evaluate( ocr.FIND_BOX )
		page.evaluate( END , True )
	elif action == "bottom":
		to_bottom( page , 25 )
	elif action == "type":
		subprocess.run( [ "xdotool" , "type" , "--delay" , "30" , "--file" , "-" ] , input=given[ "text" ].encode() , check=True , timeout=60 )
	elif action == "key":
		desktop.xdotool( "key" , KEYS[ given[ "key" ] ] )
	elif action == "back":
		page.go_back( wait_until="domcontentloaded" , timeout=30_000 )
	elif action == "forward":
		page.go_forward( wait_until="domcontentloaded" , timeout=30_000 )
	elif action == "reload":
		page.reload( wait_until="domcontentloaded" , timeout=30_000 )


def answer( page , given , job ):
	if given[ "action" ] == "read":
		job.deadline = time.monotonic() + 60
		return pages.finish( page.evaluate , time.sleep , job )
	if given[ "action" ] == "capture":
		return capture( page )
	ran = run( page , given[ "code" ] ) if given[ "action" ] == "run" else None
	act( page , given )
	if given[ "action" ] != "look":
		pages.settle( page.evaluate , time.sleep , time.monotonic() + 6 , 0.6 )
	# The script or the press may have opened a tab, or closed this one.
	if page.is_closed() and page.context.pages:
		page = page.context.pages[ -1 ]
	seen = page.evaluate( LOOK )
	if ran:
		seen[ "result" ] , seen[ "threw" ] , seen[ "result_cut" ] = ran[ 0 ][ :MAX_RESULT ] , ran[ 1 ] , len( ran[ 0 ] ) > MAX_RESULT
	if given.get( "picture" ):
		seen[ "picture" ] = base64.b64encode( page.screenshot( type="jpeg" , quality=65 ) ).decode()
	return seen


def main():
	# What a library prints must not land among the answers.
	out = os.fdopen( os.dup( 1 ) , "w" )
	os.dup2( 2 , 1 )
	job = Job( json.loads( sys.argv[ 1 ] ) )
	with desktop.opened( job ) as first:
		for line in sys.stdin:
			given = json.loads( line )
			# A link may have opened a tab; the newest one is in front.
			page = first.context.pages[ -1 ] if first.context.pages else first.context.new_page()
			try:
				said = answer( page , given , job )
			except Exception as err:
				traceback.print_exc()
				said = { "error": f"{type( err ).__name__}: {( str( err ).splitlines() or [ '' ] )[ 0 ][ :300 ]}" , "code": "failed" }
			out.write( json.dumps( said ) + "\n" )
			out.flush()


main()
