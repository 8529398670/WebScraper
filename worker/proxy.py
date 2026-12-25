"""A small HTTP proxy that only reaches public addresses.

Every engine goes through it. A page can name any address in a redirect, a
frame or a script, so the check cannot be left to the first address alone. The
name is resolved here and the checked address is the one dialled.
"""

import asyncio
import ipaddress
import socket
from urllib.parse import urlsplit

PORT = 3128
LIMIT = 64 * 1024


class Refused( Exception ):
    pass


def is_public( address ):
    ip = ipaddress.ip_address( address )
    mapped = getattr( ip , "ipv4_mapped" , None )
    return ( mapped or ip ).is_global and not ip.is_multicast


async def public_address( host , port , allowed ):
    loop = asyncio.get_running_loop()
    found = await loop.getaddrinfo( host , port , type=socket.SOCK_STREAM )
    addresses = [ row[ 4 ][ 0 ] for row in found ]
    if host not in allowed:
        addresses = [ address for address in addresses if is_public( address ) ]
    if not addresses:
        raise Refused( host )
    # The container has no IPv6 route unless Docker was given one.
    addresses.sort( key=lambda address: ":" in address )
    return addresses[ 0 ]


async def pump( reader , writer ):
    try:
        while data := await reader.read( LIMIT ):
            writer.write( data )
            await writer.drain()
    except ( OSError , asyncio.IncompleteReadError ):
        pass
    finally:
        writer.close()


async def handle( reader , writer , allowed ):
    far = None
    try:
        head = await asyncio.wait_for( reader.readuntil( b"\r\n\r\n" ) , 20 )
        first , rest = head.split( b"\r\n" , 1 )
        method , target , version = first.decode( "latin-1" ).split( " " , 2 )
        if method == "CONNECT":
            host , _ , port = target.rpartition( ":" )
            host , port = host.strip( "[]" ) , int( port )
        else:
            parts = urlsplit( target )
            if parts.scheme != "http" or not parts.hostname:
                raise Refused( target )
            host , port = parts.hostname , parts.port or 80
        address = await public_address( host , port , allowed )
        far_reader , far = await asyncio.wait_for( asyncio.open_connection( address , port ) , 20 )
        if method == "CONNECT":
            writer.write( b"HTTP/1.1 200 OK\r\n\r\n" )
        else:
            path = ( parts.path or "/" ) + ( "?" + parts.query if parts.query else "" )
            lines = [ line for line in rest.split( b"\r\n" ) if line and not line.lower().startswith( ( b"proxy-" , b"connection:" ) ) ]
            # One request for each connection, so every one is checked.
            lines.append( b"Connection: close" )
            far.write( f"{method} {path} {version}\r\n".encode( "latin-1" ) + b"\r\n".join( lines ) + b"\r\n\r\n" )
        await asyncio.gather( pump( reader , far ) , pump( far_reader , writer ) )
    except Refused:
        writer.write( b"HTTP/1.1 403 Private address\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" )
    except ( OSError , ValueError , asyncio.TimeoutError , asyncio.IncompleteReadError , asyncio.LimitOverrunError ):
        writer.write( b"HTTP/1.1 502 Unreachable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" )
    finally:
        for stream in ( far , writer ):
            if stream is not None and not stream.is_closing():
                stream.close()


async def serve( allowed=() ):
    return await asyncio.start_server( lambda r , w: handle( r , w , allowed ) , "127.0.0.1" , PORT , limit=LIMIT )
