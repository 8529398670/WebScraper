"""A website of our own to test every method on. Standard library only.

/plain     ordinary HTML
/script    text built by JavaScript
/lazy      twelve blocks, each loaded when the one above is reached
/shadow    text inside a web component
/refuse    403 for a client that does not look like a browser
/canvas    text drawn on a canvas, scrolled by the page's own code
/wide      a table that has to be panned sideways
/captcha   a page that is only a CAPTCHA
/inside    redirects to a private address
/docs/     six pages that link to each other, two of them one page, and one
           that robots.txt keeps crawlers out of
/app/      four pages whose text and links are built by JavaScript, and one
           that robots.txt keeps crawlers out of
/file.bin  three million bytes
/video     a page with a video, its sound and its words
"""

import http.server
import pathlib
import subprocess
import sys
import threading

WORDS = "The harbour ferry leaves at seven and returns before the evening tide."
SCRIPT = "document.getElementById( 'root' ).innerHTML = '<h2>Built late</h2><p>" + WORDS + " marker-script</p>'.repeat( 8 );"
LAZY = """let n = 0; const add = () => { if ( n < 12 ) { n++; const p = document.createElement( 'p' );
p.style.height = '700px'; p.textContent = 'Block ' + n + ' marker-lazy-' + n; document.querySelector( 'main' ).append( p ); } };
add(); add(); addEventListener( 'scroll' , () => { if ( innerHeight + scrollY > document.body.scrollHeight - 300 ) add(); } );"""
CANVAS = """const c = document.querySelector( 'canvas' ) , g = c.getContext( '2d' ); let y = 0;
c.width = innerWidth * devicePixelRatio; c.height = innerHeight * devicePixelRatio;
const draw = () => { g.setTransform( devicePixelRatio , 0 , 0 , devicePixelRatio , 0 , -y * devicePixelRatio );
g.fillStyle = 'white'; g.fillRect( 0 , y , innerWidth , innerHeight ); g.fillStyle = 'black'; g.font = '22px Liberation Sans';
for ( let i = 1; i <= 60; i++ ) g.fillText( 'Canvas line number ' + i + ' about the harbour ferry' , 40 , i * 44 ); };
draw(); addEventListener( 'wheel' , ( e ) => { y = Math.max( 0 , Math.min( 60 * 44 + 60 - innerHeight , y + e.deltaY ) ); draw(); } );"""


def page( body , title="Test page" ):
	return f"<!doctype html><html lang=en><head><meta charset=utf-8><title>{title}</title></head><body>{body}</body></html>"


WIDE = "".join(
	"<tr>" + "".join( f"<td style='min-width:260px;font:20px Liberation Sans;padding:14px'>Row {r} column {c}</td>" for c in range( 1 , 13 ) ) + "</tr>"
	for r in range( 1 , 9 )
)
PAGES = {
	"/plain": page( "<main><h1>Harbour</h1>" + f"<p>{WORDS} marker-plain</p>" * 8 + "</main>" ) ,
	"/script": page( f"<div id=root></div><script>/*{'x' * 9000}*/{SCRIPT}</script>" ) ,
	"/lazy": page( f"<main></main><script>{LAZY}</script>" ) ,
	"/shadow": page( "<main><h1>Parts</h1><x-a></x-a></main><script>customElements.define( 'x-a' , class extends HTMLElement { connectedCallback() { this.attachShadow( { mode: 'open' } ).innerHTML = '<p>" + ( WORDS + " marker-shadow " ) * 6 + "</p>' } } )</script>" ) ,
	"/canvas": page( f"<style>body{{margin:0;overflow:hidden}}canvas{{width:100vw;height:100vh;display:block}}</style><canvas></canvas><script>{CANVAS}</script>" ) ,
	"/wide": page( f"<main><h1>Timetable</h1><table>{WIDE}</table></main>" ) ,
	"/captcha": page( "<div class=g-recaptcha data-sitekey=test></div><p>Verify you are human</p>" , "Are you a robot?" ) ,
}
DOCS = "".join( f"<li><a href='/docs/{n}'>Chapter {n}</a></li>" for n in ( 1 , 2 , 3 , 4 , "again" , "secret" ) )
PAGES[ "/docs/" ] = page( f"<main><h1>Handbook</h1><p>{WORDS} marker-doc-0</p><ul>{DOCS}</ul><a href='/plain'>Elsewhere</a></main><img src='/dot.png'>" , "Handbook" )
for n in ( 1 , 2 , 3 , 4 , "secret" ):
	PAGES[ f"/docs/{n}" ] = page( f"<main><h1>Chapter {n}</h1><p>{WORDS} marker-doc-{n}</p></main>" , f"Chapter {n}" )
PAGES[ "/docs/again" ] = PAGES[ "/docs/1" ]
APP = "".join( f"<li><a href=/app/{n}>Room {n}</a></li>" for n in ( 1 , 2 , 3 , "secret" ) ) + "<a href=/plain>Elsewhere</a><a href=/app/plan.pdf>Plan</a>"
for n in ( "" , 1 , 2 , 3 , "secret" ):
	PAGES[ f"/app/{n}" ] = page( f"<div id=root></div><script>setTimeout( () => {{ document.getElementById( 'root' ).innerHTML = '<h1>Room {n}</h1><p>{WORDS} marker-app-' + '{n or 0}</p>{APP}'; }} , 300 )</script>" , f"Room {n}" )
PAGES[ "/video" ] = page( "<h1>Film</h1><video controls src=/clip.mp4><track kind=subtitles srclang=en src=/clip.vtt></video>" , "Harbour film" )

FILES = {
	"/robots.txt": ( "text/plain" , b"User-agent: *\nDisallow: /docs/secret\nDisallow: /app/secret\n" ) ,
	"/file.bin": ( "application/octet-stream" , bytes( range( 250 ) ) * 12_000 ) ,
	"/dot.png": ( "image/png" , bytes.fromhex( "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000d49444154789c6360606060000000050001a5f645400000000049454e44ae426082" ) ) ,
	"/clip.vtt": ( "text/vtt" , b"WEBVTT\n\n00:00.000 --> 00:01.000\nThe ferry leaves\n\n00:01.000 --> 00:02.000\nmarker-words at seven\n" ) ,
}


def clip():
	subprocess.run( [ "ffmpeg" , "-v" , "error" , "-f" , "lavfi" , "-i" , "testsrc=d=2:s=320x240" , "-f" , "lavfi" , "-i" , "sine=d=2" , "-pix_fmt" , "yuv420p" , "-y" , "/tmp/clip.mp4" ] , check=True )
	FILES[ "/clip.mp4" ] = ( "video/mp4" , pathlib.Path( "/tmp/clip.mp4" ).read_bytes() )


class Handler( http.server.BaseHTTPRequestHandler ):
	def do_GET( self ):
		path = self.path.split( "?" )[ 0 ]
		if path == "/inside":
			self.send_response( 302 )
			self.send_header( "Location" , "http://127.0.0.1:8100/health" )
			self.end_headers()
			return
		if path in FILES:
			self.file( *FILES[ path ] )
			return
		status , body = 200 , PAGES.get( path )
		if path == "/refuse":
			is_browser = any( name in self.headers.get( "User-Agent" , "" ) for name in ( "Chrome/" , "Firefox/" , "Safari/" ) )
			status , body = ( 200 , PAGES[ "/plain" ] ) if is_browser else ( 403 , page( "<p>Forbidden</p>" ) )
		if body is None:
			status , body = 404 , page( "<p>No such page</p>" )
		data = body.encode()
		self.send_response( status )
		self.send_header( "Content-Type" , "text/html; charset=utf-8" )
		self.send_header( "Content-Length" , str( len( data ) ) )
		self.end_headers()
		if self.command != "HEAD":
			self.wfile.write( data )

	def do_HEAD( self ):
		self.do_GET()

	def file( self , kind , data ):
		self.send_response( 200 )
		self.send_header( "Content-Type" , kind )
		self.send_header( "Content-Length" , str( len( data ) ) )
		self.end_headers()
		if self.command != "HEAD":
			self.wfile.write( data )

	def log_message( self , *_ ):
		pass


clip()
# wget2 needs the usual port.
threading.Thread( target=http.server.ThreadingHTTPServer( ( "0.0.0.0" , 80 ) , Handler ).serve_forever , daemon=True ).start()
http.server.ThreadingHTTPServer( ( "0.0.0.0" , int( sys.argv[ 1 ] ) if len( sys.argv ) > 1 else 8000 ) , Handler ).serve_forever()
