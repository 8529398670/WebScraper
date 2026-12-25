"""SeleniumBase in its UC mode: Selenium with a patched driver. Its CAPTCHA
helpers are not used: a CAPTCHA is for a person."""

import importlib.util
import pathlib
import shutil
import socket
import sys
import time

from worker import chrome , page as pages


def read( job ):
    # It patches its driver inside its own package before each use, and the
    # image is read-only, so each job runs a copy.
    own = pathlib.Path( importlib.util.find_spec( "seleniumbase" ).origin ).parent
    shutil.copytree( own , f"{job.folder}/lib/seleniumbase" )
    sys.path.insert( 0 , f"{job.folder}/lib" )
    from seleniumbase import Driver
    # Its usual port is the same for every job, so two at once would share a browser.
    with socket.socket() as probe:
        probe.bind( ( "127.0.0.1" , 0 ) )
        port = probe.getsockname()[ 1 ]
    with chrome.display():
        driver = Driver(
            uc=True , headed=True , proxy=job.proxy.removeprefix( "http://" ) , locale_code=job.locale,
            chromium_arg=[ *chrome.FLAGS , f"--remote-debugging-port={port}" , *( [] if chrome.SANDBOX else [ "--no-sandbox" ] ) ],
        )
        try:
            driver.set_page_load_timeout( min( 40 , job.left() ) )
            driver.get( job.url )
            answer = pages.finish( lambda code: driver.execute_script( f"return ( {code} )()" ) , time.sleep , job )
            answer[ "status" ] = None
            return answer
        finally:
            driver.quit()
