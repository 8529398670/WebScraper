"""The tools with Playwright's API: Playwright itself with three browsers,
Patchright and Camoucat."""

import time
from contextlib import contextmanager

from worker import chrome , page as pages


@contextmanager
def opened( job ):
    proxy = { "server": job.proxy }
    if job.variant == "camoucat":
        from camoucat import Camoucat
        # Firefox goes around a proxy for this machine's own addresses unless it
        # is told not to.
        prefs = { "network.proxy.allow_hijacking_localhost": True , "network.proxy.no_proxies_on": "" }
        with Camoucat( headless=True , proxy=proxy , locale=job.locale , firefox_user_prefs=prefs ) as browser:
            yield browser.new_page()
        return
    if job.variant == "patchright":
        from patchright.sync_api import sync_playwright
        # Its authors ask for a kept profile, real Chrome, a window and no
        # user agent or headers of our own.
        # The screen first: the tool hands its own environment to Chrome.
        with chrome.display() , sync_playwright() as tool:
            context = tool.chromium.launch_persistent_context(
                f"{job.folder}/profile" , executable_path=chrome.PATH , headless=False , no_viewport=True,
                proxy=proxy , locale=job.locale , args=chrome.FLAGS , chromium_sandbox=chrome.SANDBOX,
            )
            yield context.pages[ 0 ] if context.pages else context.new_page()
            context.close()
        return
    from playwright.sync_api import sync_playwright
    with sync_playwright() as tool:
        options = {}
        if job.variant == "chromium":
            options = { "args": chrome.FLAGS , "chromium_sandbox": chrome.SANDBOX }
        browser = getattr( tool , job.variant ).launch( proxy=proxy , **options )
        yield browser.new_context( locale=job.locale , viewport={ "width": 1366 , "height": 900 } ).new_page()
        browser.close()


def read( job ):
    with opened( job ) as page:
        reply = page.goto( job.url , wait_until="domcontentloaded" , timeout=min( 40 , job.left() ) * 1000 )
        answer = pages.finish( page.evaluate , time.sleep , job )
        answer[ "status" ] = reply.status if reply else None
        return answer
