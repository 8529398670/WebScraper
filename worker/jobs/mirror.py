"""A copy of a site that opens without the internet, made by wget2 and packed
into one zip."""

import re
import shutil
import zipfile
from urllib.parse import urlsplit

from worker.run_task import Failed

DRAWN = "css|js|mjs|png|jpe?g|gif|svg|webp|avif|ico|woff2?|ttf|otf"


def run( task ):
	if urlsplit( task.url ).port not in ( None , 80 , 443 ):
		# Through a proxy, this wget2 asks for the usual port whatever the address says.
		raise Failed( "only sites on the usual ports can be copied" )
	site = task.home / "site"
	host = urlsplit( task.url ).hostname
	folder = urlsplit( task.url ).path.rpartition( "/" )[ 0 ] + "/"
	# What is under the address, and what its pages are drawn with, wherever that is.
	only = [ "--filter-urls" , f"--accept-regex=.*{re.escape( folder )}.*|.*[.]({DRAWN})([?].*)?" ] if folder != "/" else []
	count = 0

	def line( text ):
		nonlocal count
		count += 1
		task.progress( count , note=text )

	task.tool( [
		"wget2" , "--recursive" , *only ,
		# With any other depth, this wget2 follows no links once it fetches pictures too.
		"--level=0" ,
		"--page-requisites" , "--convert-links" , "--adjust-extension" ,
		"--wait=0.25" , "--max-threads=4" , "--timeout=30" , "--tries=2" , "--no-verbose" ,
		f"--quota={task.max_bytes}" , f"--user-agent={task.user_agent}" , f"--directory-prefix={site}" , task.url ,
		# 8 is an error from the site for one of the files, such as a dead link.
	] , line , ok=( 0 , 8 ) )
	found = [ entry for entry in sorted( site.rglob( "*" ) ) if entry.is_file() and not entry.is_symlink() ]
	if not found:
		raise Failed( "nothing could be copied from this site" )
	with zipfile.ZipFile( f"{host}.zip" , "w" , zipfile.ZIP_DEFLATED ) as pack:
		for entry in found:
			pack.write( entry , entry.relative_to( site ) )
	shutil.rmtree( site , ignore_errors=True )
	task.progress( len( found ) , len( found ) , now=True )
	return f"{len( found )} files from {host}"
