"""What every browser engine does with a page once it is open."""

import time

# Brings text in open shadow roots into the page, where a copy of the HTML
# would not have it.
FLATTEN = """() => {
	const walk = ( root ) => {
		for ( const node of root.querySelectorAll( "*" ) ) {
			if ( node.shadowRoot && !node.dataset.flattened ) {
				walk( node.shadowRoot );
				const copy = document.createElement( "div" );
				copy.innerHTML = node.shadowRoot.innerHTML;
				copy.querySelectorAll( "style , script" ).forEach( ( one ) => one.remove() );
				node.dataset.flattened = "1";
				node.appendChild( copy );
			}
		}
	};
	walk( document );
}"""

SIZE = """() => ( {
	text: document.body ? document.body.innerText.length : 0,
	height: document.documentElement.scrollHeight,
	view: window.innerHeight,
	at: window.scrollY,
} )"""

HTML = "() => document.documentElement.outerHTML"


def settle( evaluate , sleep , deadline , quiet=1.0 ):
    """Waits until the page's text stops growing, or the deadline."""
    last , since = -1 , time.monotonic()
    while time.monotonic() < deadline:
        try:
            size = evaluate( SIZE )[ "text" ]
        except Exception:  # the page is moving to another address
            size = -1
        if size != last:
            last , since = size , time.monotonic()
        elif size > 0 and time.monotonic() - since >= quiet:
            return
        sleep( 0.25 )


def scroll( evaluate , sleep , deadline , step=None ):
    """Goes down the page one screen at a time, so lists that load as they are
    reached are loaded. Answers whether the end was reached."""
    still = 0
    while time.monotonic() < deadline:
        before = evaluate( SIZE )
        if step:
            step()
        else:
            evaluate( "() => window.scrollBy( 0 , Math.round( window.innerHeight * 0.85 ) )" )
        sleep( 0.35 )
        after = evaluate( SIZE )
        if after[ "at" ] <= before[ "at" ] and after[ "height" ] <= before[ "height" ]:
            still += 1
            if still >= 3:
                evaluate( "() => window.scrollTo( 0 , 0 )" )
                return True
        else:
            still = 0
    return False


def finish( evaluate , sleep , job , step=None ):
    """Settles, scrolls and copies the page."""
    settle( evaluate , sleep , min( job.deadline , time.monotonic() + 12 ) )
    notes = []
    if not scroll( evaluate , sleep , min( job.deadline - 5 , time.monotonic() + 25 ) , step ):
        notes.append( "the page kept growing while it was scrolled, so its end was not reached" )
    evaluate( FLATTEN )
    return { "html": evaluate( HTML ) , "url": evaluate( "() => location.href" ) , "notes": notes }
