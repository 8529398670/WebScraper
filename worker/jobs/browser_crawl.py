"""Follows a site's links with Crawlee, opening each page in Chromium, for sites
whose pages are built by JavaScript. It makes the same pages.jsonl as crawl.py.
Crawlee has a Python environment of its own (docker/Dockerfile.worker)."""

import asyncio
import json
import time
from datetime import timedelta
from types import SimpleNamespace
from urllib.parse import urlsplit

from crawlee import ConcurrencySettings
from crawlee.configuration import Configuration
from crawlee.crawlers import PlaywrightCrawler
from crawlee.proxy_configuration import ProxyConfiguration
from crawlee.storage_clients import MemoryStorageClient

from worker import chrome , page as pages
from worker.run_task import Failed

LINKS = "() => [ ...document.querySelectorAll( 'a[href]' ) ].map( ( one ) => one.href ).filter( ( one ) => typeof one === 'string' )"
# Not pages: a browser would download these, or show them with no text.
FILES = (
	".7z" , ".apk" , ".avi" , ".bin" , ".bmp" , ".bz2" , ".css" , ".dmg" , ".doc" , ".docx" , ".epub" , ".exe" , ".flac" , ".gif" , ".gz" , ".ico" , ".iso" ,
	".jpeg" , ".jpg" , ".js" , ".m4a" , ".mkv" , ".mov" , ".mp3" , ".mp4" , ".msi" , ".ogg" , ".pdf" , ".png" , ".ppt" , ".pptx" , ".rar" , ".svg" , ".tar" ,
	".tgz" , ".wav" , ".webm" , ".webp" , ".xls" , ".xlsx" , ".xz" , ".zip" ,
)
# Seconds one page may take once it is open.
PAGE = 50


class Site:
	def __init__( self , task , out ):
		self.task , self.out = task , out
		self.most = int( task.given[ "max_pages" ] )
		self.max_page = int( task.given.get( "max_page_bytes" ) or 8_000_000 )
		# Only addresses whose path begins with this are followed.
		self.under = task.given.get( "under" ) or "/"
		self.host = urlsplit( task.url ).hostname.removeprefix( "www." )
		self.pages = self.lost = self.size = 0
		self.kept_out = set()
		self.first_problem = ""
		self.is_too_large = False

	def is_here( self , url ):
		parts = urlsplit( url )
		host = parts.hostname or ""
		return parts.scheme in ( "http" , "https" ) and ( host == self.host or host.endswith( "." + self.host ) )

	def is_wanted( self , url ):
		path = urlsplit( url ).path or "/"
		return self.is_here( url ) and path.startswith( self.under ) and not path.lower().endswith( FILES )

	def lose( self , problem ):
		self.lost += 1
		self.first_problem = self.first_problem or problem

	async def skipped( self , url , reason ):
		if reason == "robots_txt":
			self.kept_out.add( url )

	async def failed( self , context , error ):
		self.lose( ( str( error ).splitlines() or [ type( error ).__name__ ] )[ 0 ][ :200 ] )

	async def handle( self , context ):
		kind = context.response.headers.get( "content-type" , "" )
		if self.pages >= self.most or not any( word in kind for word in ( "html" , "text/" , "json" , "xml" ) ):
			return
		loop = asyncio.get_running_loop()

		def evaluate( code ):
			return asyncio.run_coroutine_threadsafe( context.page.evaluate( code ) , loop ).result( 20 )

		answer = await asyncio.to_thread( pages.finish , evaluate , time.sleep , SimpleNamespace( deadline=time.monotonic() + PAGE ) )
		# A page may have sent the browser to another site.
		if not self.is_here( answer[ "url" ] ):
			return
		if len( answer[ "html" ].encode() ) > self.max_page:
			self.lose( "the page is too large" )
			return
		links = await context.page.evaluate( LINKS )
		# Another page may have been the last one while this one was read.
		if self.pages >= self.most or self.is_too_large:
			return
		# What the browser shows is HTML, whatever the site sent.
		line = json.dumps( { "url": answer[ "url" ] , "type": "text/html" , "body": answer[ "html" ] } ) + "\n"
		if self.size + len( line ) > self.task.max_bytes * 2:
			self.is_too_large = True
			self.crawler.stop( "size" )
			return
		self.out.write( line )
		self.pages += 1
		self.size += len( line )
		self.task.progress( self.pages , self.most , answer[ "url" ] )
		if self.pages >= self.most:
			self.crawler.stop( "enough pages" )
			return
		await context.add_requests( [ url for url in dict.fromkeys( links ) if self.is_wanted( url ) ] , strategy="all" )

	async def crawl( self ):
		self.crawler = PlaywrightCrawler(
			configuration=Configuration( disable_browser_sandbox=not chrome.SANDBOX , headless=True , storage_dir=f"{self.task.folder}/storage" ) ,
			storage_client=MemoryStorageClient() ,
			browser_type="chromium" ,
			browser_launch_options={ "args": chrome.FLAGS , "chromium_sandbox": chrome.SANDBOX , "proxy": { "server": self.task.proxy } } ,
			browser_new_context_options={ "locale": self.task.locale , "viewport": { "width": 1366 , "height": 900 } } ,
			# A crawler does not pretend to be somebody's own browser.
			fingerprint_generator=None ,
			proxy_configuration=ProxyConfiguration( proxy_urls=[ self.task.proxy ] ) ,
			respect_robots_txt_file=True ,
			retry_on_blocked=False ,
			max_request_retries=1 ,
			# A few more than are kept, for those that turn out not to be text.
			max_requests_per_crawl=self.most + 20 ,
			max_crawl_depth=int( self.task.given.get( "max_depth" ) or 0 ) or None ,
			concurrency_settings=ConcurrencySettings( max_concurrency=2 , desired_concurrency=2 , max_tasks_per_minute=60 ) ,
			navigation_timeout=timedelta( seconds=40 ) ,
			request_handler_timeout=timedelta( seconds=PAGE + 30 ) ,
			configure_logging=False ,
			request_handler=self.handle ,
		)
		self.crawler.failed_request_handler( self.failed )
		self.crawler.on_skipped_request( self.skipped )
		await self.crawler.run( [ self.task.url ] )


def run( task ):
	with open( "pages.jsonl" , "w" , encoding="utf-8" ) as out:
		site = Site( task , out )
		asyncio.run( site.crawl() )
	kept_out = len( site.kept_out )
	if not site.pages:
		raise Failed( "the site's robots.txt asks crawlers to stay out" if kept_out else f"no page could be read ({site.first_problem or 'no answer'})" )
	if kept_out:
		task.notes.append( f"{kept_out} addresses were left alone, because the site's robots.txt asks for it" )
	if site.lost:
		task.notes.append( f"{site.lost} pages could not be read" )
	if site.pages >= site.most:
		task.notes.append( f"it stopped at {site.most} pages; the site may have more" )
	if site.is_too_large:
		task.notes.append( "it stopped early, because the crawl became too large" )
	task.progress( site.pages , site.pages , now=True )
