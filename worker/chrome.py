"""How Google Chrome is started, whichever tool starts it."""

import os
import subprocess
import time
from contextlib import contextmanager

PATH = "/usr/bin/google-chrome-stable"


def _can_sandbox():
    """Chrome's own sandbox needs user namespaces, which some hosts refuse."""
    return subprocess.run( [ "unshare" , "--user" , "true" ] , capture_output=True ).returncode == 0


SANDBOX = _can_sandbox()

FLAGS = [
    "--disable-dev-shm-usage",
    # Without this Chrome skips the proxy for this machine's own addresses.
    "--proxy-bypass-list=<-loopback>",
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    "--disable-quic",
]


@contextmanager
def display( size="1366x900x24" ):
    """A virtual screen with a window manager, for this process's children."""
    read , write = os.pipe()
    screen = subprocess.Popen(
        [ "Xvfb" , "-displayfd" , str( write ) , "-screen" , "0" , size , "-nolisten" , "tcp" ],
        pass_fds=[ write ] , stderr=subprocess.DEVNULL,
    )
    os.close( write )
    with os.fdopen( read ) as told:
        number = told.readline().strip()
    if not number:
        raise RuntimeError( "the virtual screen did not start" )
    os.environ[ "DISPLAY" ] = f":{number}"
    manager = subprocess.Popen( [ "openbox" ] , stdout=subprocess.DEVNULL , stderr=subprocess.DEVNULL )
    time.sleep( 0.3 )
    try:
        yield
    finally:
        manager.terminate()
        screen.terminate()
