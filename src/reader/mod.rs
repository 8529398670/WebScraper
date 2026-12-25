//! Reading any public web page as text: fetch it, take its words out by the
//! site's rules, and cut them into parts a chat can take. Nothing is left out
//! without saying so.

mod climb;
pub mod fetch;
mod html;
pub mod live;
mod parts;
pub mod search;
pub mod sources;
pub mod tasks;
pub mod texts;
mod wiki;
mod worker;

use std::collections::HashMap;
use std::sync::{ Arc , Condvar , LazyLock , Mutex , MutexGuard , PoisonError };
use std::time::{ Duration , Instant };

use scraper::Selector;
use sha2::{ Digest , Sha256 };
use url::Url;

#[cfg( test )]
pub use climb::LADDER;
pub use climb::{ Found as FoundPage , Tried };
pub use html::{ Link , Section };
pub use parts::Part;
pub use wiki::{ Found , search as search_wikipedia };

use crate::config::Config;
use crate::db::Store;
use crate::errors::{ Refusal , Result , as_refusal , conflict , invalid_field , not_found };
use crate::models::sites::{ self , Attempt , Method , Site };
use crate::time::Time;
use html::{ Extracted , Rules };
use parts::Piece;

const MAX_KEPT_PAGES: usize = 40;
/// Characters of text the kept pages may hold together.
const MAX_KEPT_TEXT: usize = 20_000_000;

/// A page that has been read.
pub struct Document {
	pub url: String,
	pub title: String,
	pub site: String,
	pub description: String,
	pub language: String,
	/// How it was read: a method's name, or text or pdf for a file.
	pub method: &'static str,
	pub fetched_at: Time,
	pub sections: Vec<Section>,
	/// The part each section begins in, from 1.
	pub begins: Vec<usize>,
	pub parts: Vec<Part>,
	pub links: Vec<Link>,
	pub total_chars: usize,
	/// Names this reading, so a cursor from another one is noticed.
	pub version: String,
	pub warnings: Vec<String>,
	/// The methods that did not give the page, before the one that did.
	pub tried: Vec<Tried>,
	/// Some of the page could not be read, so no answer about it is complete.
	pub is_cut: bool,
	pub part_tokens: usize,
	pub whole_page: bool,
}

struct Kept {
	document: Arc<Document>,
	at: Instant,
}

static KEPT: LazyLock<Mutex<HashMap<String , Kept>>> = LazyLock::new( Mutex::default );

/// What a page is read with.
pub struct Request {
	pub config: Arc<Config>,
	/// Whose pages these are: an instance never sees another's.
	pub scope: String,
	/// The account, for the live browser.
	pub who: String,
	/// Where what worked is remembered.
	pub store: Arc<Store>,
	pub url: Url,
	pub site: Option<Site>,
	/// One method to use, or `Auto` to go up the ladder whatever the site's rules say.
	pub method: Option<Method>,
	pub whole_page: bool,
	pub refresh: bool,
}

/// How long one call waits for a page. A chat gives up on a tool that takes
/// much longer, so the reading goes on and the next call picks it up.
const WAIT: Duration = Duration::from_secs( 45 );

#[derive( Default )]
struct Progress {
	step: &'static str,
	done: Option<Result<Arc<Document> , Refusal>>,
}

type Reading = Arc<( Mutex<Progress> , Condvar )>;

static READING: LazyLock<Mutex<HashMap<String , Reading>>> = LazyLock::new( Mutex::default );

fn held<T>( lock: &Mutex<T> ) -> MutexGuard<'_ , T> {
	lock.lock().unwrap_or_else( PoisonError::into_inner )
}

/// Reads a page, or answers the copy read a moment ago. The flag says which.
pub fn open( request: Request ) -> Result<( Arc<Document> , bool )> {
	let site = request.site.clone().unwrap_or_default();
	let minutes = site.cache_minutes.unwrap_or( request.config.reader.cache_minutes as u64 );
	let rules = serde_json::to_string( &site )?;
	// What the live browser shows is one account's own, sign-ins included.
	let method = match request.method {
		Some( Method::Live ) => format!( "live {}" , request.who ),
		other => other.map_or( "" , Method::name ).to_string(),
	};
	let key = format!( "{}\n{}\n{}\n{method}\n{rules}" , request.scope , request.url , request.whole_page );
	let reading = {
		let mut all = held( &READING );
		if let Some( reading ) = all.get( &key ) {
			reading.clone()
		} else {
			if !request.refresh && let Some( document ) = kept( &key , minutes ) {
				return Ok( ( document , true ) );
			}
			let reading = Reading::default();
			all.insert( key.clone() , reading.clone() );
			let ours = reading.clone();
			let runtime = tokio::runtime::Handle::current();
			std::thread::spawn( move || {
				let _inside = runtime.enter();
				let work = std::panic::AssertUnwindSafe( || read( &request , &site , &|step| held( &ours.0 ).step = step.name() ) );
				let done = match std::panic::catch_unwind( work ) {
					Ok( Ok( document ) ) => Ok( Arc::new( document ) ),
					Ok( Err( err ) ) => Err( as_refusal( &err ).cloned().unwrap_or_else( || {
						eprintln!( "[reader] {}: {err:#}" , request.url );
						conflict( "the page could not be read because something failed here" )
					} ) ),
					Err( _ ) => Err( conflict( "the page could not be read because something failed here" ) ),
				};
				if let Ok( document ) = &done {
					keep( key.clone() , document );
				}
				held( &READING ).remove( &key );
				held( &ours.0 ).done = Some( done );
				ours.1.notify_all();
			} );
			reading
		}
	};
	let ( progress , _ ) = reading.1.wait_timeout_while( held( &reading.0 ) , WAIT , |now| now.done.is_none() ).unwrap_or_else( PoisonError::into_inner );
	match &progress.done {
		Some( Ok( document ) ) => Ok( ( document.clone() , false ) ),
		Some( Err( refusal ) ) => Err( refusal.clone().into() ),
		None => {
			let message = format!( "still reading this page (now with {}). Ask again with the same address to get it" , progress.step );
			Err( conflict( message ).code( "still_reading" ).retry_after( 5 ).into() )
		}
	}
}

fn read( request: &Request , site: &Site , say: &dyn Fn( Method ) ) -> Result<Document> {
	let host = request.url.host_str().unwrap_or_default().to_string();
	let learned = request.store.read( |tx| sites::learned( tx , &host ) )?;
	let plan = climb::plan( request , site , learned.as_ref() );
	let found = climb::climb( request , site , &plan.methods , say )?;
	// A page nothing could read says nothing about the methods: the site may be
	// down. So what is known stays as it was.
	let taught: Vec<Attempt> = found.attempts.iter().filter( |one| one.method.can_be_learned() ).copied().collect();
	if taught.iter().any( |one| one.worked ) {
		let was_checked = plan.kind == climb::PlanKind::Ladder;
		// The page is read by now, so a note that cannot be kept does not lose it.
		if let Err( err ) = request.store.write( |tx| sites::learn( tx , &host , &taught , was_checked ) ) {
			eprintln!( "[reader] what worked for {host} was not kept: {err:#}" );
		}
	}
	Ok( build( request , site , found ) )
}

fn kept( key: &str , minutes: u64 ) -> Option<Arc<Document>> {
	let kept = KEPT.lock().unwrap_or_else( PoisonError::into_inner );
	let found = kept.get( key )?;
	( found.at.elapsed() < Duration::from_secs( minutes.saturating_mul( 60 ) ) ).then( || found.document.clone() )
}

fn keep( key: String , document: &Arc<Document> ) {
	let mut kept = KEPT.lock().unwrap_or_else( PoisonError::into_inner );
	kept.insert( key , Kept { document: document.clone() , at: Instant::now() } );
	loop {
		let text: usize = kept.values().map( |found| found.document.total_chars ).sum();
		if kept.len() <= MAX_KEPT_PAGES && text <= MAX_KEPT_TEXT {
			return;
		}
		let Some( oldest ) = kept.iter().min_by_key( |( _ , found )| found.at ).map( |( key , _ )| key.clone() ) else { return };
		kept.remove( &oldest );
	}
}

fn rules( site: &Site , whole_page: bool ) -> Rules {
	let parse = |list: &[ String ]| list.iter().filter_map( |css| Selector::parse( css ).ok() ).collect();
	Rules {
		content: parse( &site.content ),
		keep: parse( &site.keep ),
		drop: parse( &site.drop ),
		images: site.images.unwrap_or( true ),
		links: site.links,
		whole_page,
	}
}

#[derive( PartialEq )]
enum Shape {
	Html,
	Json,
	Text,
	Pdf,
	Other,
}

fn kind_of( fetched: &fetch::Fetched ) -> Shape {
	let media_type = fetched.media_type.as_str();
	let start = String::from_utf8_lossy( &fetched.body[ ..fetched.body.len().min( 1024 ) ] ).trim_start().to_ascii_lowercase();
	let looks_html = start.starts_with( "<!doctype html" ) || start.starts_with( "<html" );
	match media_type {
		"text/html" | "application/xhtml+xml" => Shape::Html,
		_ if looks_html => Shape::Html,
		"application/pdf" => Shape::Pdf,
		_ if fetched.body.starts_with( b"%PDF-" ) => Shape::Pdf,
		"application/json" => Shape::Json,
		_ if media_type.ends_with( "+json" ) => Shape::Json,
		"application/xml" | "application/javascript" | "application/yaml" | "application/x-yaml" => Shape::Text,
		_ if media_type.starts_with( "text/" ) || media_type.ends_with( "+xml" ) && media_type != "image/svg+xml" => Shape::Text,
		_ => Shape::Other,
	}
}

/// The body as text: by its byte order mark, then the header, then what the
/// page says of itself, then UTF-8 if it is valid, then Windows' western set.
fn decode( body: &[ u8 ] , charset: Option<&str> , is_html: bool ) -> String {
	let named = charset.map( str::to_string ).or_else( || {
		let start = String::from_utf8_lossy( &body[ ..body.len().min( 4096 ) ] ).to_ascii_lowercase();
		let at = start.find( "charset=" ).filter( |_| is_html )?;
		let name: String = start[ at + 8.. ]
			.trim_start_matches( [ '"' , '\'' , ' ' ] )
			.chars()
			.take_while( |letter| letter.is_ascii_alphanumeric() || matches!( letter , '-' | '_' ) )
			.collect();
		Some( name )
	} );
	let encoding = named.and_then( |name| encoding_rs::Encoding::for_label( name.as_bytes() ) ).unwrap_or_else( || {
		if std::str::from_utf8( body ).is_ok() { encoding_rs::UTF_8 } else { encoding_rs::WINDOWS_1252 }
	} );
	encoding.decode( body ).0.into_owned()
}

fn plain( text: String ) -> Extracted {
	let blocks = text.replace( "\r\n" , "\n" ).split( "\n\n" ).map( |block| block.trim_matches( '\n' ).to_string() ).filter( |block| !block.trim().is_empty() ).collect();
	Extracted { sections: vec![ Section { blocks , ..Section::default() } ] , ..Extracted::default() }
}

fn hash_of( text: &str ) -> [ u8; 32 ] {
	Sha256::digest( text.as_bytes() ).into()
}

fn heading( section: &Section ) -> Option<String> {
	( section.level > 0 ).then( || format!( "{} {}" , "#".repeat( section.level.into() ) , section.title ) )
}

fn pieces( sections: &[ Section ] , first: usize ) -> Vec<Piece> {
	let mut pieces = Vec::new();
	for ( at , section ) in sections.iter().enumerate() {
		let texts = heading( section ).into_iter().chain( section.blocks.iter().cloned() );
		pieces.extend( texts.map( |text| Piece { section: first + at , text } ) );
	}
	pieces
}

fn build( request: &Request , site: &Site , page: FoundPage ) -> Document {
	let FoundPage { url , extracted: found , method , warnings , is_cut , tried , .. } = page;
	let part_tokens = site.part_tokens.unwrap_or( request.config.reader.part_tokens as u64 ) as usize;
	let parts = parts::split( pieces( &found.sections , 0 ) , part_tokens );
	let mut begins = vec![ 1; found.sections.len() ];
	for ( at , part ) in parts.iter().enumerate().rev() {
		for section in &part.sections {
			if let Some( begin ) = begins.get_mut( *section ) {
				*begin = at + 1;
			}
		}
	}
	let mut hash = Sha256::new();
	for part in &parts {
		hash.update( part.text.as_bytes() );
		hash.update( [ 0 ] );
	}
	Document {
		title: if found.title.is_empty() { url.to_string() } else { found.title },
		site: site.site.clone(),
		url: url.to_string(),
		description: found.description,
		language: found.language,
		method,
		fetched_at: Time::now(),
		total_chars: parts.iter().map( |part| part.text.chars().count() ).sum(),
		sections: found.sections,
		begins,
		parts,
		links: found.links,
		version: hex::encode( &hash.finalize()[ ..4 ] ),
		warnings,
		tried,
		is_cut,
		part_tokens,
		whole_page: request.whole_page,
	}
}

/// Where the next part is, and which reading it belongs to.
#[derive( Debug , PartialEq )]
pub struct Cursor {
	pub part: usize,
	pub whole_page: bool,
	pub version: String,
}

impl Cursor {
	pub fn parse( text: &str ) -> Result<Cursor , Refusal> {
		let bad = || invalid_field( "cursor" , "cursor must be the next_cursor of an earlier answer" );
		let ( place , version ) = text.trim().split_once( '-' ).ok_or_else( bad )?;
		let ( whole_page , part ) = match place.strip_prefix( 'w' ) {
			Some( part ) => ( true , part ),
			None => ( false , place ),
		};
		let part = part.parse().ok().filter( |part| *part > 0 ).ok_or_else( bad )?;
		Ok( Cursor { part , whole_page , version: version.to_string() } )
	}
}

impl Document {
	/// The cursor of a part, when there is one.
	pub fn cursor( &self , part: usize ) -> Option<String> {
		let mark = if self.whole_page { "w" } else { "" };
		( part <= self.parts.len() ).then( || format!( "{mark}{part}-{}" , self.version ) )
	}

	/// A section by its number in the outline or by its title, with the smaller
	/// sections under it.
	pub fn section( &self , wanted: &str ) -> Result<std::ops::Range<usize>> {
		let wanted = wanted.trim();
		let number = wanted.parse::<usize>().ok().filter( |number| ( 1..=self.sections.len() ).contains( number ) );
		let start = match number {
			Some( number ) => number - 1,
			None => self.section_named( wanted )?,
		};
		let level = self.sections[ start ].level;
		let after = self.sections[ start + 1.. ].iter().position( |section| level == 0 || section.level <= level );
		Ok( start..after.map_or( self.sections.len() , |count| start + 1 + count ) )
	}

	fn section_named( &self , wanted: &str ) -> Result<usize> {
		let plain = |text: &str| text.to_lowercase().split_whitespace().collect::<Vec<_>>().join( " " );
		let wanted_plain = plain( wanted );
		let matching = |test: &dyn Fn( &str ) -> bool| -> Vec<usize> {
			let found = self.sections.iter().enumerate().filter( |( _ , section )| test( &plain( &section.title ) ) );
			found.map( |( at , _ )| at ).collect()
		};
		let mut found = matching( &|title| title == wanted_plain );
		if found.is_empty() && !wanted_plain.is_empty() {
			found = matching( &|title| title.contains( &wanted_plain ) );
		}
		let named = |list: &[ usize ]| {
			let names = list.iter().take( 40 ).map( |at| format!( "{}. {}" , at + 1 , self.sections[ *at ].title ) );
			names.collect::<Vec<_>>().join( "; " )
		};
		match found.as_slice() {
			[ only ] => Ok( *only ),
			[] => {
				let all: Vec<usize> = ( 0..self.sections.len() ).collect();
				Err( not_found( format!( "no section is called \"{wanted}\". The sections are: {}" , named( &all ) ) ).into() )
			}
			several => Err( conflict( format!( "several sections match \"{wanted}\"; use a number: {}" , named( several ) ) ).into() ),
		}
	}

	pub fn section_parts( &self , range: std::ops::Range<usize> ) -> Vec<Part> {
		let first = range.start;
		parts::split( pieces( &self.sections[ range ] , first ) , self.part_tokens )
	}

	/// Passages with the words in them: the exact words first, and with none of
	/// those, passages that have every word somewhere.
	pub fn find( &self , wanted: &str ) -> Vec<( usize , String )> {
		let wanted = wanted.to_lowercase();
		let words: Vec<&str> = wanted.split_whitespace().collect();
		let phrase = words.join( " " );
		let search = |test: &dyn Fn( &str ) -> bool , mark: &str| -> Vec<( usize , String )> {
			let mut found = Vec::new();
			for ( at , section ) in self.sections.iter().enumerate() {
				for text in std::iter::once( &section.title ).chain( &section.blocks ) {
					if test( &text.to_lowercase() ) {
						found.push( ( at , around( text , mark ) ) );
					}
				}
			}
			found
		};
		let exact = search( &|text| text.contains( &phrase ) , &phrase );
		if !exact.is_empty() || words.len() < 2 {
			return exact;
		}
		search( &|text| words.iter().all( |word| text.contains( word ) ) , words[ 0 ] )
	}
}

/// The stretch of a long passage around what was looked for.
fn around( text: &str , wanted: &str ) -> String {
	const BEFORE: usize = 200;
	const LENGTH: usize = 600;
	let letters: Vec<char> = text.chars().collect();
	if letters.len() <= LENGTH {
		return text.to_string();
	}
	let lower = text.to_lowercase();
	let at = lower.find( wanted ).map_or( 0 , |at| lower[ ..at ].chars().count() );
	let start = at.saturating_sub( BEFORE ).min( letters.len() - LENGTH );
	let end = start + LENGTH;
	let shown: String = letters[ start..end ].iter().collect();
	let lead = if start > 0 { "... " } else { "" };
	let tail = if end < letters.len() { " ..." } else { "" };
	format!( "{lead}{}{tail}" , shown.trim() )
}

#[cfg( test )]
mod tests {
	use super::*;

	fn document( html: &str , part_tokens: u64 ) -> Document {
		let ( _folder , store ) = crate::models::credentials::test_support::store();
		let url = Url::parse( "https://example.com/" ).unwrap();
		let request = Request {
			config: Arc::new( Config::defaults() ),
			scope: "x".into(),
			who: "x/1".into(),
			store: Arc::new( store ),
			url: url.clone(),
			site: None,
			method: None,
			whole_page: false,
			refresh: false,
		};
		let site = Site { part_tokens: Some( part_tokens ) , ..Site::default() };
		let found = html::extract( html , &url , &rules( &site , false ) );
		let page = FoundPage { url , extracted: found , method: "html" , warnings: Vec::new() , is_cut: false , tried: Vec::new() , attempts: Vec::new() };
		build( &request , &site , page )
	}

	const PAGE: &str = "<p>Lead<h2>History</h2><p>Old<h3>Early history</h3><p>Older<h2>Uses</h2><p>Many uses, and the last fact.";

	#[test]
	fn a_section_brings_the_ones_under_it() {
		let page = document( PAGE , 1000 );
		assert_eq!( page.section( "history" ).unwrap() , 1..3 );
		assert_eq!( page.section( "3" ).unwrap() , 2..3 );
		assert_eq!( page.section( "early" ).unwrap() , 2..3 );
		assert_eq!( page.section( "1" ).unwrap() , 0..1 );
		assert!( page.section( "nothing" ).unwrap_err().to_string().contains( "4. Uses" ) );
		assert_eq!( page.section_parts( 1..3 )[ 0 ].text , "## History\n\nOld\n\n### Early history\n\nOlder" );
	}

	#[test]
	fn a_title_that_fits_two_sections_is_asked_about() {
		let page = document( "<h2>Early life</h2>a<h2>Early work</h2>b" , 1000 );
		assert!( page.section( "early" ).unwrap_err().to_string().contains( "1. Early life; 2. Early work" ) );
	}

	#[test]
	fn the_outline_says_where_each_section_begins() {
		let html = format!( "<h2>One</h2><p>{}<h2>Two</h2><p>end" , "word ".repeat( 400 ) );
		let page = document( &html , 200 );
		assert!( page.parts.len() > 2 );
		assert_eq!( page.begins , [ 1 , page.parts.len() ] );
	}

	#[test]
	fn a_cursor_survives_the_trip() {
		let page = document( PAGE , 1000 );
		assert_eq!( page.cursor( 2 ) , None );
		let cursor = Cursor::parse( &page.cursor( 1 ).unwrap() ).unwrap();
		assert_eq!( cursor , Cursor { part: 1 , whole_page: false , version: page.version.clone() } );
		assert!( Cursor::parse( "w3-abc" ).unwrap().whole_page );
		for bad in [ "" , "2" , "0-a" , "x-a" ] {
			assert!( Cursor::parse( bad ).is_err() , "{bad}" );
		}
	}

	#[test]
	fn words_are_found_together_or_apart() {
		let page = document( PAGE , 1000 );
		assert_eq!( page.find( "LAST fact" ).len() , 1 );
		assert_eq!( page.find( "fact many" ).len() , 1 );
		assert!( page.find( "absent" ).is_empty() );
		assert!( around( &format!( "{}\u{130}needle{}" , "\u{e9}".repeat( 900 ) , "z".repeat( 900 ) ) , "needle" ).contains( "needle" ) );
	}

	#[test]
	fn old_pages_are_read_in_their_own_letters() {
		assert_eq!( decode( b"caf\xe9" , Some( "iso-8859-1" ) , true ) , "caf\u{e9}" );
		assert_eq!( decode( b"<meta charset=\"windows-1251\">\xcf" , None , true ).chars().last() , Some( '\u{41f}' ) );
		assert_eq!( decode( "caf\u{e9}".as_bytes() , None , true ) , "caf\u{e9}" );
		assert_eq!( decode( b"caf\xe9" , None , true ) , "caf\u{e9}" );
	}
}
