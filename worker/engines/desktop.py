"""Real Chrome in a window, with the operating system's mouse and keyboard.
Playwright reads the page and waits; xdotool scrolls and clicks."""

import pathlib
import subprocess
import time
from contextlib import contextmanager

from worker import chrome , page as pages


def xdotool( *words ):
    subprocess.run( [ "xdotool" , *map( str , words ) ] , check=True , capture_output=True , timeout=10 )


def wheel( clicks=4 ):
    for _ in range( clicks ):
        xdotool( "click" , 5 )
        time.sleep( 0.06 )


@contextmanager
def opened( job , scale=1 , size=( 1366 , 900 ) ):
    from playwright.sync_api import sync_playwright
    # Chrome picks a free port and writes it here, so two can run at once.
    told = pathlib.Path( job.folder , "profile" , "DevToolsActivePort" )
    with chrome.display( f"{size[ 0 ]}x{size[ 1 ]}x24" ):
        browser = subprocess.Popen(
            [
                chrome.PATH , *chrome.FLAGS , *( [] if chrome.SANDBOX else [ "--no-sandbox" ] ),
                f"--proxy-server={job.proxy}" , f"--user-data-dir={job.folder}/profile" , f"--lang={job.locale}",
                "--remote-debugging-port=0" , "--no-first-run" , "--no-default-browser-check",
                f"--force-device-scale-factor={scale}" , "--window-position=0,0",
                f"--window-size={size[ 0 ]},{size[ 1 ]}" , "about:blank",
            ],
            stdout=subprocess.DEVNULL , stderr=subprocess.DEVNULL,
        )
        try:
            for _ in range( 60 ):
                if told.exists() and told.read_text().count( "\n" ):
                    break
                time.sleep( 0.25 )
            port = told.read_text().split()[ 0 ]
            with sync_playwright() as tool:
                context = tool.chromium.connect_over_cdp( f"http://127.0.0.1:{port}" ).contexts[ 0 ]
                yield context.pages[ 0 ] if context.pages else context.new_page()
        finally:
            browser.terminate()


def read( job ):
    with opened( job ) as page:
        reply = page.goto( job.url , wait_until="domcontentloaded" , timeout=min( 40 , job.left() ) * 1000 )
        # The wheel turns whatever is under the pointer.
        xdotool( "mousemove" , 680 , 520 )
        answer = pages.finish( page.evaluate , time.sleep , job , wheel )
        answer[ "status" ] = reply.status if reply else None
        return answer
