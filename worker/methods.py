"""Every way this worker can read a page, from the lightest to the heaviest.

The server decides the order and when to go on to the next one. What is listed
here is what a site's rules or a request may name.
"""

METHODS = {
	# name: ( module , variant , seconds it may take )
	"curl_cffi": ( "fingerprint" , "chrome" , 30 ) ,
	"lightpanda": ( "lightpanda" , "" , 40 ) ,
	"playwright": ( "playwrights" , "chromium" , 75 ) ,
	"playwright_firefox": ( "playwrights" , "firefox" , 75 ) ,
	"playwright_webkit": ( "playwrights" , "webkit" , 75 ) ,
	"patchright": ( "playwrights" , "patchright" , 75 ) ,
	"camoucat": ( "playwrights" , "camoucat" , 90 ) ,
	"nodriver": ( "cdp" , "nodriver" , 75 ) ,
	"zendriver": ( "cdp" , "zendriver" , 75 ) ,
	"puppeteer": ( "puppeteer" , "" , 75 ) ,
	"seleniumbase": ( "selenium" , "" , 90 ) ,
	"desktop": ( "desktop" , "" , 100 ) ,
	"ocr": ( "ocr" , "" , 170 ) ,
}

# Not a way to fetch: text out of a file the server already has.
DOCUMENTS = { "pdf": ( "pdf" , "" , 60 ) }
