"""One page in one HTML file, pictures and styles included, with SingleFile."""

import re

from worker import chrome
from worker.run_task import Failed


def run( task ):
	task.progress( 0 , 1 , "opening the page" , now=True )
	flags = [ *( [] if chrome.SANDBOX else [ "--no-sandbox" ] ) , "--proxy-bypass-list=<-loopback>" , f"--lang={task.locale}" ]
	task.tool( [
		"single-file" , task.url , "page.html" , f"--browser-executable-path={chrome.PATH}" , *( f"--browser-arg={flag}" for flag in flags ) ,
		# For the browser, and for what SingleFile fetches by itself.
		f"--http-proxy-server={task.proxy}" , "--network-timeout=20000" ,
		"--browser-width=1366" , "--browser-height=900" , "--browser-load-max-time=60000" , "--browser-capture-max-time=90000" ,
		"--load-deferred-images=true" , "--filename-conflict-action=overwrite" ,
		# With a proxy in the environment it asks that for its own Chrome, and hangs.
	] , in_environment=False )
	page = task.files / "page.html"
	if not page.exists() or not page.stat().st_size:
		raise Failed( "the page could not be saved" )
	with page.open( encoding="utf-8" , errors="replace" ) as text:
		found = re.search( r"(?is)<title[^>]*>(.*?)</title>" , text.read( 400_000 ) )
	title = " ".join( found[ 1 ].split() ) if found else ""
	page.rename( task.files / f"{re.sub( r'[^\w .,()-]+' , ' ' , title ).strip()[ :100 ] or 'page'}.html" )
	task.progress( 1 , 1 , now=True )
	return title
