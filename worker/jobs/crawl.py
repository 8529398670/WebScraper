"""Follows a site's links with Scrapy. Each page is a line of pages.jsonl with
its HTML; the server takes the text out, as it does for any other page."""

import json
from urllib.parse import urlsplit

import scrapy
from scrapy.crawler import CrawlerProcess
from scrapy.linkextractors import LinkExtractor

from worker.run_task import Failed


class Site( scrapy.Spider ):
	name = "site"
	links = LinkExtractor( unique=True )

	def __init__( self , task , out ):
		super().__init__()
		self.task , self.out = task , out
		self.most = int( task.given[ "max_pages" ] )
		# Only addresses whose path begins with this are followed.
		self.under = task.given.get( "under" ) or "/"
		self.allowed_domains = [ urlsplit( task.url ).hostname.removeprefix( "www." ) ]
		self.pages = self.lost = self.size = 0
		self.first_problem = ""

	async def start( self ):
		yield scrapy.Request( self.task.url , callback=self.parse , errback=self.failed )

	def failed( self , failure ):
		self.lost += 1
		reply = getattr( failure.value , "response" , None )
		self.first_problem = self.first_problem or ( f"HTTP {reply.status}" if reply is not None else type( failure.value ).__name__ )

	def parse( self , response ):
		if not isinstance( response , scrapy.http.TextResponse ) or self.pages >= self.most:
			return
		kind = response.headers.get( "Content-Type" , b"" ).decode( "latin-1" )
		line = json.dumps( { "url": response.url , "type": kind , "body": response.text } ) + "\n"
		if self.size + len( line ) > self.task.max_bytes * 2:
			self.crawler.engine.close_spider( self , "size" )
			return
		self.out.write( line )
		self.pages += 1
		self.size += len( line )
		self.task.progress( self.pages , self.most , response.url )
		if isinstance( response , scrapy.http.HtmlResponse ):
			for link in self.links.extract_links( response ):
				if ( urlsplit( link.url ).path or "/" ).startswith( self.under ):
					yield response.follow( link , callback=self.parse , errback=self.failed )


def run( task ):
	task.use_proxy()
	process = CrawlerProcess( {
		"ROBOTSTXT_OBEY": True ,
		"USER_AGENT": task.user_agent ,
		"DEFAULT_REQUEST_HEADERS": { "Accept": "text/html,application/xhtml+xml,*/*;q=0.8" , "Accept-Language": task.language } ,
		# A few more than are kept, for those that turn out not to be text.
		"CLOSESPIDER_PAGECOUNT": int( task.given[ "max_pages" ] ) + 20 ,
		"DEPTH_LIMIT": int( task.given.get( "max_depth" ) or 0 ) ,
		# Breadth first, so a small limit gets the main pages.
		"DEPTH_PRIORITY": 1 ,
		"SCHEDULER_DISK_QUEUE": "scrapy.squeues.PickleFifoDiskQueue" ,
		"SCHEDULER_MEMORY_QUEUE": "scrapy.squeues.FifoMemoryQueue" ,
		"CONCURRENT_REQUESTS_PER_DOMAIN": 4 ,
		"DOWNLOAD_DELAY": 0.25 ,
		"AUTOTHROTTLE_ENABLED": True ,
		"AUTOTHROTTLE_START_DELAY": 0.5 ,
		"DOWNLOAD_TIMEOUT": 30 ,
		"DOWNLOAD_MAXSIZE": int( task.given.get( "max_page_bytes" ) or 8_000_000 ) ,
		"TELNETCONSOLE_ENABLED": False ,
		"LOG_LEVEL": "WARNING" ,
	} )
	crawler = process.create_crawler( Site )
	with open( "pages.jsonl" , "w" , encoding="utf-8" ) as out:
		process.crawl( crawler , task , out )
		process.start()
	site , stats = crawler.spider , crawler.stats.get_stats()
	kept_out = stats.get( "robotstxt/forbidden" , 0 )
	if not site.pages:
		raise Failed( "the site's robots.txt asks crawlers to stay out" if kept_out else f"no page could be read ({site.first_problem or 'no answer'})" )
	if kept_out:
		task.notes.append( f"{kept_out} addresses were left alone, because the site's robots.txt asks for it" )
	if site.lost > kept_out:
		task.notes.append( f"{site.lost - kept_out} pages could not be read" )
	if site.pages >= site.most:
		task.notes.append( f"it stopped at {site.most} pages; the site may have more" )
	if stats.get( "finish_reason" ) == "size":
		task.notes.append( "it stopped early, because the crawl became too large" )
	task.progress( site.pages , site.pages , now=True )
