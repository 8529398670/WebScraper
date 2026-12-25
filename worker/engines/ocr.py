"""The last way to read a page: look at it. Real Chrome draws it, it is
scrolled down and panned across, and the pictures are read by Tesseract.

The page says where it is scrolled to, so tiles are joined by position and not
by guessing. A page that draws its own scrolling is turned with the mouse wheel
until the picture stops changing.
"""

import html
import io
import statistics
import time

import pytesseract
from PIL import Image , ImageChops

from worker import page as pages
from worker.engines import desktop

SCALE = 2
WINDOW = ( 1366 * SCALE , 960 * SCALE )
OVERLAP = 0.15
MAX_ROWS = 60
MAX_COLUMNS = 6
UNSURE = 60

# Marks what scrolls: the page, or the largest box in it that does.
FIND_BOX = """() => {
	const page = document.scrollingElement;
	const area = ( box ) => box.clientWidth * box.clientHeight;
	const moves = ( box ) => {
		const style = getComputedStyle( box );
		return /auto|scroll/.test( style.overflowY + style.overflowX )
			&& ( box.scrollHeight > box.clientHeight + 40 || box.scrollWidth > box.clientWidth + 40 );
	};
	window.__box = page;
	if ( page.scrollHeight <= innerHeight + 40 && page.scrollWidth <= innerWidth + 40 ) {
		const boxes = [ ...document.querySelectorAll( "body *" ) ].filter( ( box ) => area( box ) > innerWidth * innerHeight * 0.2 && moves( box ) );
		boxes.sort( ( a , b ) => area( b ) - area( a ) );
		if ( boxes[ 0 ] ) window.__box = boxes[ 0 ];
	}
	const own = window.__box !== page;
	const place = own ? window.__box.getBoundingClientRect() : { left: 0 , top: 0 };
	return {
		left: Math.max( 0 , place.left ) , top: Math.max( 0 , place.top ),
		width: Math.min( window.__box.clientWidth , innerWidth ) , height: Math.min( window.__box.clientHeight , innerHeight ),
		full_width: window.__box.scrollWidth , full_height: window.__box.scrollHeight,
	};
}"""

MOVE = """( [ x , y ] ) => {
	window.__box.scrollTo( { left: x , top: y , behavior: "instant" } );
	return [ window.__box.scrollLeft , window.__box.scrollTop , window.__box.scrollHeight ];
}"""

# Bars that stay in place would cover text and be read again in every tile.
HIDE_BARS = """() => {
	for ( const one of document.querySelectorAll( "body *" ) ) {
		const kind = getComputedStyle( one ).position;
		if ( kind === "fixed" ) one.style.setProperty( "visibility" , "hidden" , "important" );
		if ( kind === "sticky" ) one.style.setProperty( "position" , "static" , "important" );
	}
}"""


def picture( page , box ):
    clip = { "x": box[ "left" ] , "y": box[ "top" ] , "width": box[ "width" ] , "height": box[ "height" ] }
    return Image.open( io.BytesIO( page.screenshot( clip=clip , scale="device" ) ) ).convert( "RGB" )


def lines_of( image ):
    """Every line Tesseract finds: its paragraph, place, height, words and how
    sure it is."""
    data = pytesseract.image_to_data( image , output_type=pytesseract.Output.DICT , timeout=60 )
    found = {}
    for at , word in enumerate( data[ "text" ] ):
        sure = float( data[ "conf" ][ at ] )
        if sure < 0 or not word.strip():
            continue
        key = ( data[ "block_num" ][ at ] , data[ "par_num" ][ at ] , data[ "line_num" ][ at ] )
        found.setdefault( key , [] ).append( ( data[ "top" ][ at ] , data[ "height" ][ at ] , word , sure ) )
    for ( block , paragraph , _ ) , words in found.items():
        top = min( word[ 0 ] for word in words )
        bottom = max( word[ 0 ] + word[ 1 ] for word in words )
        yield {
            "paragraph": ( block , paragraph ) , "middle": ( top + bottom ) / 2,
            "height": statistics.median( word[ 1 ] for word in words ),
            "text": " ".join( word[ 2 ] for word in words ) , "sure": [ word[ 3 ] for word in words ],
        }


def by_position( page , box , deadline ):
    """Tiles by the page's own scroll position. Each line belongs to the one
    row its middle falls in."""
    across = max( 1 , int( box[ "width" ] * ( 1 - OVERLAP ) ) )
    down = max( 1 , int( box[ "height" ] * ( 1 - OVERLAP ) ) )
    margin = box[ "height" ] * OVERLAP / 2
    lines , y , done_to , row , at_end = [] , 0 , 0.0 , 0 , False
    width = min( box[ "full_width" ] , across * MAX_COLUMNS + box[ "width" ] )
    while row < MAX_ROWS and time.monotonic() < deadline:
        at_x , at_y , full = page.evaluate( MOVE , [ 0 , y ] )
        if row == 1:
            page.evaluate( HIDE_BARS )
        time.sleep( 0.4 )
        full = page.evaluate( "() => window.__box.scrollHeight" )
        if width > box[ "width" ] + 40:
            whole = Image.new( "RGB" , ( int( width * SCALE ) , int( box[ "height" ] * SCALE ) ) , "white" )
            x = 0
            while True:
                at_x = page.evaluate( MOVE , [ x , at_y ] )[ 0 ]
                time.sleep( 0.2 )
                whole.paste( picture( page , box ) , ( int( at_x * SCALE ) , 0 ) )
                if at_x + box[ "width" ] >= width - 2 or at_x < x:
                    break
                x += across
        else:
            whole = picture( page , box )
        at_end = at_y + box[ "height" ] >= full - 2
        until = float( "inf" ) if at_end else at_y + box[ "height" ] - margin
        for line in lines_of( whole ):
            middle = at_y + line[ "middle" ] / SCALE
            if done_to <= middle < until:
                lines.append( { **line , "paragraph": ( row , *line[ "paragraph" ] ) } )
        done_to , row = until , row + 1
        if at_end:
            break
        y = at_y + down
    return lines , at_end


def by_wheel( page , box , deadline ):
    """For pages that draw their own scrolling, such as a canvas."""
    lines , last , row = [] , None , 0
    desktop.xdotool( "mousemove" , WINDOW[ 0 ] // 2 , WINDOW[ 1 ] // 2 )
    while row < MAX_ROWS and time.monotonic() < deadline:
        now = picture( page , box )
        if last is not None and ImageChops.difference( last , now ).getbbox() is None:
            return lines , True
        found = [ { **line , "paragraph": ( row , *line[ "paragraph" ] ) } for line in lines_of( now ) ]
        # Drop the lines at the top that ended the last picture.
        old = [ line[ "text" ] for line in lines[ -80: ] ]
        new = [ line[ "text" ] for line in found ]
        same = next( ( n for n in range( min( len( old ) , len( new ) ) , 0 , -1 ) if old[ -n: ] == new[ :n ] ) , 0 )
        lines += found[ same: ]
        last , row = now , row + 1
        desktop.wheel( 3 )
        time.sleep( 0.5 )
    return lines , False


def as_html( title , lines ):
    """Paragraphs, with lines much taller than the rest as headings."""
    usual = statistics.median( line[ "height" ] for line in lines ) if lines else 0
    out , words , last = [] , [] , None

    def close():
        if words:
            out.append( f"<p>{html.escape( ' '.join( words ) )}</p>" )
            words.clear()

    for line in lines:
        if line[ "height" ] > usual * 1.45 and len( line[ "text" ] ) < 120:
            close()
            out.append( f"<h2>{html.escape( line[ 'text' ] )}</h2>" )
        else:
            if line[ "paragraph" ] != last:
                close()
            words.append( line[ "text" ] )
        last = line[ "paragraph" ]
    close()
    return f"<html><head><title>{html.escape( title )}</title></head><body><main>{''.join( out )}</main></body></html>"


def read( job ):
    with desktop.opened( job , SCALE , WINDOW ) as page:
        reply = page.goto( job.url , wait_until="domcontentloaded" , timeout=min( 40 , job.left() ) * 1000 )
        pages.settle( page.evaluate , time.sleep , time.monotonic() + 10 , 1.5 )
        pages.scroll( page.evaluate , time.sleep , time.monotonic() + 20 )
        box = page.evaluate( FIND_BOX )
        moves = box[ "full_height" ] > box[ "height" ] + 40 or box[ "full_width" ] > box[ "width" ] + 40
        lines , is_whole = ( by_position if moves else by_wheel )( page , box , job.deadline - 5 )
        title , url = page.title() , page.url
    sure = [ value for line in lines for value in line[ "sure" ] ]
    notes = [ "read by looking at the page (OCR), so single letters and numbers may be wrong" ]
    unsure = sum( value < UNSURE for value in sure )
    if sure and unsure > len( sure ) * 0.05:
        notes.append( f"{unsure} of {len( sure )} words were hard to read" )
    if not is_whole:
        notes.append( "the page was too long to look at to its end" )
    return { "html": as_html( title , lines ) , "url": url , "status": reply.status if reply else None , "notes": notes , "is_cut": not is_whole }
