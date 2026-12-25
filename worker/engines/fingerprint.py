"""curl_cffi: one HTTP request with a browser's TLS and HTTP/2 handshake."""

import base64

from curl_cffi import requests


def read( job ):
    with requests.Session( impersonate="chrome" , proxy=job.proxy , timeout=job.left() , max_redirects=10 ) as session:
        reply = session.get( job.url , headers={ "Accept-Language": job.language } , stream=True )
        body , is_cut = bytearray() , False
        for chunk in reply.iter_content():
            body += chunk
            if len( body ) > job.max_bytes:
                del body[ job.max_bytes: ]
                is_cut = True
                break
        reply.close()
    return {
        "url": str( reply.url ),
        "status": reply.status_code,
        "content_type": reply.headers.get( "content-type" , "" ),
        "body": base64.b64encode( bytes( body ) ).decode(),
        "is_cut": is_cut,
        "notes": [],
    }
