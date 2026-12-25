"""One file of any size, with aria2: several connections, and it carries on
after a break."""

import re

from worker.run_task import Failed


def run( task ):
	def line( text ):
		# [#2089b0 400.0KiB/33.2MiB(1%) CN:1 DL:115.7KiB ETA:4m51s]
		found = re.search( r"\((\d+)%\)" , text )
		if found:
			task.progress( int( found[ 1 ] ) , 100 , text.strip( "[]" ) )

	task.tool( [
		"aria2c" , f"--all-proxy={task.proxy}" , "--no-conf" , "--split=4" , "--max-connection-per-server=4" ,
		"--summary-interval=1" , "--console-log-level=warn" , "--allow-overwrite=true" , "--auto-file-renaming=false" , "--file-allocation=none" ,
		# A torrent or a list of links is saved as the file it is, not followed.
		"--follow-torrent=false" , "--follow-metalink=false" , "--max-tries=4" , "--timeout=60" , "--content-disposition-default-utf8=true" ,
		f"--user-agent={task.user_agent}" , "--dir=." , "--" , task.url ,
	] , line )
	if not any( entry.is_file() for entry in task.files.iterdir() ):
		raise Failed( "nothing was downloaded" )
	task.progress( 100 , 100 , now=True )
