"""A real Chrome window that stays open between requests, driven with the
operating system's mouse and keyboard.

It reads one JSON command a line on stdin and answers one JSON line on stdout.
A person uses it from the app's Browser screen, to answer a CAPTCHA or sign in;
an agent uses it to do something that takes several steps.
"""

import base64
import json
import os
import subprocess
import sys
import time
import traceback

from worker import page as pages
from worker.engines import desktop
from worker.proxy import PORT

KEYS = {
    "enter": "Return" , "tab": "Tab" , "escape": "Escape" , "backspace": "BackSpace" , "delete": "Delete",
    "up": "Up" , "down": "Down" , "left": "Left" , "right": "Right" , "page_up": "Prior" , "page_down": "Next",
    "home": "Home" , "end": "End" , "space": "space" , "select_all": "ctrl+a",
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


class Job:
    def __init__( self , given ):
        self.language = given.get( "accept_language" ) or "en-US"
        self.locale = self.language.split( "," )[ 0 ].strip() or "en-US"
        self.proxy = f"http://127.0.0.1:{PORT}"
        self.folder = os.environ[ "HOME" ]
        self.deadline = 0.0


def pointer( page , x , y ):
    left , top = page.evaluate( CORNER )
    desktop.xdotool( "mousemove" , left + int( x ) , top + int( y ) )
    time.sleep( 0.08 )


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
    elif action == "type":
        subprocess.run( [ "xdotool" , "type" , "--delay" , "30" , "--file" , "-" ] , input=given[ "text" ].encode() , check=True , timeout=60 )
    elif action == "key":
        desktop.xdotool( "key" , KEYS[ given[ "key" ] ] )
    elif action == "back":
        page.go_back( wait_until="domcontentloaded" , timeout=30_000 )


def answer( page , given , job ):
    if given[ "action" ] == "read":
        job.deadline = time.monotonic() + 60
        return pages.finish( page.evaluate , time.sleep , job )
    act( page , given )
    if given[ "action" ] != "look":
        pages.settle( page.evaluate , time.sleep , time.monotonic() + 6 , 0.6 )
    seen = page.evaluate( LOOK )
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
