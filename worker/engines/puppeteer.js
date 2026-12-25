// The Node half of puppeteer.py. It opens the page, answers { status }, and then
// runs each line of code it is given: one JSON line in, one JSON line out.
"use strict";

const readline = require( "node:readline" );
const puppeteer = require( "puppeteer-core" );

const job = JSON.parse( process.argv[ 2 ] );
const say = ( value ) => process.stdout.write( JSON.stringify( value ) + "\n" );

async function main() {
	const browser = await puppeteer.launch( {
		executablePath: job.chrome,
		headless: false,
		pipe: true,
		defaultViewport: null,
		userDataDir: job.profile,
		args: [ ...job.flags , `--proxy-server=${job.proxy}` , `--lang=${job.locale}` , ...( job.sandbox ? [] : [ "--no-sandbox" ] ) ],
	} );
	const [ page ] = await browser.pages();
	const reply = await page.goto( job.url , { waitUntil: "domcontentloaded" , timeout: job.timeout } );
	say( { status: reply ? reply.status() : null } );
	for await ( const line of readline.createInterface( { input: process.stdin } ) ) {
		try {
			say( { value: await page.evaluate( `( ${JSON.parse( line )} )()` ) } );
		} catch ( err ) {
			say( { error: String( err.message || err ) } );
		}
	}
	await browser.close();
}

main().catch( ( err ) => {
	say( { error: String( err.message || err ) } );
	process.exit( 1 );
} );
