"""The text of a PDF, page by page, as HTML with a heading for each page."""

import base64
import html

import pymupdf


def read( job ):
    out = []
    with pymupdf.open( stream=base64.b64decode( job.body ) , filetype="pdf" ) as document:
        if document.needs_pass:
            raise RuntimeError( "the PDF has a password" )
        title = ( document.metadata or {} ).get( "title" ) or ""
        empty = 0
        for number , page in enumerate( document , 1 ):
            blocks = [ row[ 4 ].strip() for row in page.get_text( "blocks" , sort=True ) if row[ 6 ] == 0 ]
            blocks = [ " ".join( block.split() ) for block in blocks if block ]
            empty += not blocks
            out.append( f"<h2>Page {number}</h2>" + "".join( f"<p>{html.escape( block )}</p>" for block in blocks ) )
        count = document.page_count
    notes = [ f"{empty} of {count} pages hold no text, only pictures" ] if empty else []
    page = f"<html><head><title>{html.escape( title )}</title></head><body><main>{''.join( out )}</main></body></html>"
    return { "html": page , "url": job.url , "status": 200 , "notes": notes }
