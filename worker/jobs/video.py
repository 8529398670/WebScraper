"""A video, its sound or its words, with yt-dlp."""

import re

import yt_dlp

from worker.run_task import Failed

# What a subtitle file holds beside the words.
NOT_WORDS = re.compile( r"^(\d+|(\d+:)?\d+:\d+[.,]\d+\s+-->.*|WEBVTT.*|Kind:.*|Language:.*|NOTE.*)$" )


def words( subtitles ):
	lines = []
	for line in subtitles.splitlines():
		line = re.sub( r"<[^>]+>" , "" , line ).replace( "&nbsp;" , " " ).strip()
		# Automatic subtitles say each line again as the next one rolls in.
		if line and not NOT_WORDS.match( line ) and line not in lines[ -2: ]:
			lines.append( line )
	return "\n".join( lines )


def choices( task ):
	want , language = task.given.get( "want" ) or "video" , task.locale.split( "-" )[ 0 ]
	if want == "audio":
		return { "format": "bestaudio/best" , "postprocessors": [ { "key": "FFmpegExtractAudio" , "preferredcodec": "m4a" } ] }
	if want == "words":
		return {
			"skip_download": True , "writesubtitles": True , "writeautomaticsub": True , "subtitlesformat": "vtt/best" ,
			"subtitleslangs": [ language , f"{language}-orig" , f"{language}-US" , f"{language}-GB" ] ,
		}
	# The best that fits, up to 1080p. A size is not always known beforehand.
	fits = f"[filesize_approx<?{int( task.max_bytes * 0.8 )}]"
	return { "format": f"bv*[height<=?1080]{fits}+ba/b[height<=?1080]{fits}/bv*[height<=?480]+ba/b" , "merge_output_format": "mp4" }


def run( task ):
	def hook( state ):
		total = state.get( "total_bytes" ) or state.get( "total_bytes_estimate" )
		if total:
			title = state.get( "info_dict" , {} ).get( "title" ) or ""
			task.progress( int( 100 * state.get( "downloaded_bytes" , 0 ) / total ) , 100 , title )

	options = {
		"proxy": task.proxy , "noplaylist": True , "playlist_items": "1" , "quiet": True , "noprogress": True , "cachedir": False ,
		"outtmpl": "%(title).120B [%(id).40B].%(ext)s" , "windowsfilenames": True , "progress_hooks": [ hook ] ,
		"socket_timeout": 30 , "retries": 5 , "http_headers": { "Accept-Language": task.language } ,
		**choices( task ) ,
	}
	try:
		with yt_dlp.YoutubeDL( options ) as tool:
			about = tool.extract_info( task.url , download=True ) or {}
	except yt_dlp.utils.DownloadError as err:
		raise Failed( re.sub( r"\x1b\[[\d;]*m|ERROR: *" , "" , str( err ) ).strip()[ :300 ] )
	about = ( [ *( about.get( "entries" ) or [] ) ] or [ about ] )[ 0 ] or {}
	title = about.get( "title" ) or "video"
	found = [ entry for entry in task.files.iterdir() if entry.is_file() ]
	if options.get( "skip_download" ):
		# A person's own subtitles have the shorter name, and are better.
		best = min( ( entry for entry in found if entry.suffix == ".vtt" ) , key=lambda entry: len( entry.name ) , default=None )
		if not best:
			raise Failed( "this video has no subtitles in the language reader.accept_language asks for" )
		text = words( best.read_text( "utf-8" , "replace" ) )
		for entry in found:
			entry.unlink()
		( task.files / f"{re.sub( r'[^\w .,()-]+' , ' ' , title ).strip()[ :100 ]} (words).txt" ).write_text( text , "utf-8" )
	elif not found:
		raise Failed( "nothing was downloaded" )
	task.progress( 100 , 100 , now=True )
	seconds = int( about.get( "duration" ) or 0 )
	return "\n".join( filter( None , [ title , about.get( "uploader" ) , f"{seconds // 60} min {seconds % 60} s" if seconds else "" ] ) )
