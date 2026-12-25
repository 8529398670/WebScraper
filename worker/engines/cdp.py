"""nodriver and zendriver: real Chrome over its own protocol, no WebDriver."""

import asyncio
import importlib
import inspect
import json
import time

from worker import chrome , page as pages


async def go( job ):
    tool = importlib.import_module( job.variant )
    browser = await tool.start(
        browser_executable_path=chrome.PATH,
        headless=False,
        sandbox=chrome.SANDBOX,
        user_data_dir=f"{job.folder}/profile",
        lang=job.locale,
        browser_args=[ *chrome.FLAGS , f"--proxy-server={job.proxy}" ],
    )
    try:
        tab = await browser.get( job.url )
        loop = asyncio.get_running_loop()

        async def ask( code ):
            text = await tab.evaluate( f"JSON.stringify( ( {code} )() ) || 'null'" , return_by_value=True )
            return json.loads( text )

        def evaluate( code ):
            return asyncio.run_coroutine_threadsafe( ask( code ) , loop ).result( 20 )

        answer = await asyncio.to_thread( pages.finish , evaluate , time.sleep , job )
        answer[ "status" ] = None
        return answer
    finally:
        # One of the two tools has this as a coroutine.
        stopping = browser.stop()
        if inspect.isawaitable( stopping ):
            await stopping


def read( job ):
    with chrome.display():
        return asyncio.run( asyncio.wait_for( go( job ) , job.left() ) )
