//! How to read one website: rules an account can change, over the ones the app
//! comes with. A site with no rules is read with the defaults.

use macros::schema;
use scraper::Selector;
use serde::{ Deserialize , Serialize };

use crate::db::{ LEARNED , SITES , Tx };
use crate::errors::{ Refusal , Result , conflict , invalid_field , not_found };
use crate::reader::Learned;
use crate::time::Time;

const MAX_SITES: usize = 500;
const MAX_SELECTORS: usize = 60;
const MAX_SELECTOR: usize = 300;
const MAX_NOTE: usize = 500;
/// After this the simpler methods are tried again: sites change.
const LEARNED_DAYS: i64 = 14;

/// How a page is fetched. `Auto` begins with the simplest and goes on to the
/// next until one gives the whole page.
#[derive( Default )]
#[schema]
pub enum Method {
	#[default]
	Auto,
	Html,
	Mediawiki,
	CurlCffi,
	Lightpanda,
	Playwright,
	PlaywrightFirefox,
	PlaywrightWebkit,
	Patchright,
	Camoucat,
	Nodriver,
	Zendriver,
	Puppeteer,
	Seleniumbase,
	Desktop,
	Ocr,
	/// The page the live browser shows, after a person or an agent has used it.
	Live,
}

impl Method {
	/// The name the API and the browser worker use.
	pub fn name( self ) -> &'static str {
		match self {
			Method::Auto => "auto",
			Method::Html => "html",
			Method::Mediawiki => "mediawiki",
			Method::CurlCffi => "curl_cffi",
			Method::Lightpanda => "lightpanda",
			Method::Playwright => "playwright",
			Method::PlaywrightFirefox => "playwright_firefox",
			Method::PlaywrightWebkit => "playwright_webkit",
			Method::Patchright => "patchright",
			Method::Camoucat => "camoucat",
			Method::Nodriver => "nodriver",
			Method::Zendriver => "zendriver",
			Method::Puppeteer => "puppeteer",
			Method::Seleniumbase => "seleniumbase",
			Method::Desktop => "desktop",
			Method::Ocr => "ocr",
			Method::Live => "live",
		}
	}

	/// Whether it is a full browser, which shows a page as a person sees it.
	pub fn draws( self ) -> bool {
		!matches!( self , Method::Auto | Method::Html | Method::Mediawiki | Method::CurlCffi | Method::Lightpanda )
	}
}

/// The rules for one site. What is `None` follows the settings.
#[derive( Debug , Clone , Default , PartialEq , Serialize , Deserialize )]
#[serde( default )]
pub struct Site {
	/// A host name. It covers its subdomains too.
	pub site: String,
	pub method: Method,
	pub content: Vec<String>,
	pub keep: Vec<String>,
	pub drop: Vec<String>,
	pub images: Option<bool>,
	pub links: bool,
	pub part_tokens: Option<u64>,
	pub cache_minutes: Option<u64>,
	pub note: String,
	pub updated_at: Option<Time>,
}

/// The rules for a site, as the API shows them.
#[schema( name = "Site" )]
pub struct SiteView {
	/// The host name the rules are for, its subdomains included.
	pub site: String,
	/// auto tries every method, the simplest first, and remembers what worked. Any other is the only one used.
	pub method: Method,
	/// CSS selectors for the part of the page to read. Empty finds it automatically.
	pub content: Vec<String>,
	/// CSS selectors for things normally left out, such as a menu, to read anyway.
	pub keep: Vec<String>,
	/// CSS selectors for things to leave out.
	pub drop: Vec<String>,
	/// Whether image descriptions and captions are read.
	pub images: bool,
	/// Whether each link's address is written after its text.
	pub links: bool,
	/// The size of one part, in tokens. Null follows reader.part_tokens.
	pub part_tokens: Option<u64>,
	/// How long a page is kept. Null follows reader.cache_minutes.
	pub cache_minutes: Option<u64>,
	/// Why the rules are as they are.
	pub note: String,
	/// Whether these rules come with the app, unchanged.
	pub built_in: bool,
}

/// What to change. What is left out stays as it is.
#[derive( Default )]
pub struct Change {
	pub method: Option<Method>,
	pub content: Option<Vec<String>>,
	pub keep: Option<Vec<String>>,
	pub drop: Option<Vec<String>>,
	pub images: Option<bool>,
	pub links: Option<bool>,
	pub part_tokens: Option<u64>,
	pub cache_minutes: Option<u64>,
	pub note: Option<String>,
}

impl Site {
	pub fn view( &self ) -> SiteView {
		SiteView {
			site: self.site.clone(),
			method: self.method,
			content: self.content.clone(),
			keep: self.keep.clone(),
			drop: self.drop.clone(),
			images: self.images.unwrap_or( true ),
			links: self.links,
			part_tokens: self.part_tokens,
			cache_minutes: self.cache_minutes,
			note: self.note.clone(),
			built_in: self.updated_at.is_none(),
		}
	}
}

/// The rules the app comes with.
pub fn built_in() -> Vec<Site> {
	let wikipedia = Site {
		site: "wikipedia.org".into(),
		method: Method::Mediawiki,
		drop: [
			".mw-editsection",
			".navbox",
			".navbox-styles",
			".shortdescription",
			".ambox",
			".sistersitebox",
			".side-box",
			".portalbox",
			".mw-cite-backlink",
			"sup.reference",
			"sup.noprint",
			"#Timeline-row",
			".toc",
		]
		.map( String::from )
		.to_vec(),
		note: "Fact boxes, tables, captions and the reference list are read. Footnote marks in the text, \
		       notices and link boxes at the foot are left out."
			.into(),
		..Site::default()
	};
	vec![ wikipedia ]
}

/// A host name as it is stored: no scheme, no path, no www.
pub fn clean_host( raw: &str ) -> Result<String , Refusal> {
	let bad = || invalid_field( "site" , "site must be a host name, such as example.com" );
	let host = crate::reader::fetch::parse_url( raw ).map_err( |_| bad() )?.host_str().map( str::to_string ).ok_or_else( bad )?;
	let host = host.trim_end_matches( '.' );
	Ok( host.strip_prefix( "www." ).unwrap_or( host ).to_string() )
}

/// Every site with rules: the saved ones, then the app's own that nobody has
/// changed, by name.
pub fn list( tx: &Tx ) -> Result<Vec<Site>> {
	let mut sites: Vec<Site> = tx.list( SITES )?;
	for own in built_in() {
		if !sites.iter().any( |site| site.site == own.site ) {
			sites.push( own );
		}
	}
	sites.sort_by( |a , b| a.site.cmp( &b.site ) );
	Ok( sites )
}

/// The rules for a host: its own, or those of the closest domain above it.
pub fn for_host( tx: &Tx , host: &str ) -> Result<Option<Site>> {
	let covers = |site: &Site| host == site.site || host.strip_suffix( site.site.as_str() ).is_some_and( |rest| rest.ends_with( '.' ) );
	Ok( list( tx )?.into_iter().filter( covers ).max_by_key( |site| site.site.len() ) )
}

fn selectors( field: &str , list: Vec<String> ) -> Result<Vec<String> , Refusal> {
	let list: Vec<String> = list.into_iter().map( |css| css.trim().to_string() ).filter( |css| !css.is_empty() ).collect();
	if list.len() > MAX_SELECTORS {
		return Err( invalid_field( field , format!( "{field} takes at most {MAX_SELECTORS} selectors" ) ) );
	}
	for css in &list {
		if css.len() > MAX_SELECTOR || Selector::parse( css ).is_err() {
			return Err( invalid_field( field , format!( "{field} has a CSS selector that cannot be read: {css}" ) ) );
		}
	}
	Ok( list )
}

pub fn save( tx: &Tx , host: &str , change: Change ) -> Result<Site> {
	let host = clean_host( host )?;
	let saved: Option<Site> = tx.get( SITES , host.as_str() )?;
	if saved.is_none() && tx.list::<Site>( SITES )?.len() >= MAX_SITES {
		return Err( conflict( format!( "there are already {MAX_SITES} sites with rules" ) ).into() );
	}
	// A subdomain's own rules begin as the ones it had until now.
	let mut site = match saved {
		Some( site ) => site,
		None => for_host( tx , &host )?.unwrap_or_default(),
	};
	site.site = host;
	if let Some( method ) = change.method {
		if method == Method::Live {
			return Err( invalid_field( "method" , "live is only for one request, not for a site" ).into() );
		}
		site.method = method;
	}
	if let Some( list ) = change.content {
		site.content = selectors( "content" , list )?;
	}
	if let Some( list ) = change.keep {
		site.keep = selectors( "keep" , list )?;
	}
	if let Some( list ) = change.drop {
		site.drop = selectors( "drop" , list )?;
	}
	site.images = change.images.or( site.images );
	site.links = change.links.unwrap_or( site.links );
	site.part_tokens = change.part_tokens.or( site.part_tokens );
	site.cache_minutes = change.cache_minutes.or( site.cache_minutes );
	if let Some( note ) = change.note {
		if note.chars().count() > MAX_NOTE {
			return Err( invalid_field( "note" , format!( "note must be at most {MAX_NOTE} characters" ) ).into() );
		}
		site.note = note.trim().to_string();
	}
	site.updated_at = Some( Time::now() );
	tx.put( SITES , site.site.as_str() , &site )?;
	Ok( site )
}

/// The method that last worked for a host, when a simpler one did not.
pub fn learned( tx: &Tx , host: &str ) -> Result<Option<Method>> {
	let found: Option<Learned> = tx.get( LEARNED , host )?;
	Ok( found.filter( |found| !found.at.plus_days( LEARNED_DAYS ).is_past() ).map( |found| found.method ) )
}

/// Remembers what worked. The plain method is where every site begins, so it
/// needs no row.
pub fn learn( tx: &Tx , host: &str , method: Option<Method> ) -> Result<()> {
	match method.filter( |method| *method != Method::Html ) {
		Some( method ) => tx.put( LEARNED , host , &Learned { site: host.to_string() , method , at: Time::now() } ),
		None => tx.delete( LEARNED , host ).map( |_| () ),
	}
}

pub fn all_learned( tx: &Tx ) -> Result<Vec<Learned>> {
	tx.list( LEARNED )
}

/// Forgets the saved rules, which brings back the app's own if it has any.
pub fn reset( tx: &Tx , host: &str ) -> Result<()> {
	let host = clean_host( host )?;
	let mut had_learned = false;
	for one in all_learned( tx )?.iter().filter( |one| one.site == host || one.site.strip_prefix( "www." ) == Some( host.as_str() ) ) {
		had_learned |= tx.delete( LEARNED , one.site.as_str() )?;
	}
	if !tx.delete( SITES , host.as_str() )? && !had_learned {
		return Err( not_found( format!( "{host} has no saved rules" ) ).into() );
	}
	Ok( () )
}

#[cfg( test )]
mod tests {
	use super::*;
	use crate::models::credentials::test_support::store;

	fn drop_rule( css: &str ) -> Change {
		Change { drop: Some( vec![ css.into() ] ) , ..Change::default() }
	}

	#[test]
	fn the_closest_rules_win() {
		let ( _folder , store ) = store();
		store.write( |tx| save( tx , "https://www.example.com/page" , drop_rule( ".ad" ) ) ).unwrap();
		store.write( |tx| save( tx , "blog.example.com" , drop_rule( ".promo" ) ) ).unwrap();
		let drop = |host: &str| store.read( |tx| for_host( tx , host ) ).unwrap().map( |site| site.drop );
		assert_eq!( drop( "example.com" ) , Some( vec![ ".ad".to_string() ] ) );
		assert_eq!( drop( "www.example.com" ) , Some( vec![ ".ad".to_string() ] ) );
		assert_eq!( drop( "a.blog.example.com" ) , Some( vec![ ".promo".to_string() ] ) );
		assert_eq!( drop( "notexample.com" ) , None );
	}

	#[test]
	fn a_change_keeps_the_rest_and_a_reset_brings_back_the_apps_own() {
		let ( _folder , store ) = store();
		let change = Change { links: Some( true ) , ..Change::default() };
		let site = store.write( |tx| save( tx , "wikipedia.org" , change ) ).unwrap();
		assert!( site.links && site.method == Method::Mediawiki && !site.drop.is_empty() );
		store.write( |tx| reset( tx , "wikipedia.org" ) ).unwrap();
		assert!( !store.read( |tx| for_host( tx , "en.wikipedia.org" ) ).unwrap().unwrap().links );
		assert!( store.write( |tx| reset( tx , "wikipedia.org" ) ).is_err() );
	}

	#[test]
	fn what_worked_is_remembered_until_a_reset() {
		let ( _folder , store ) = store();
		let learned = || store.read( |tx| learned( tx , "www.example.com" ) ).unwrap();
		store.write( |tx| learn( tx , "www.example.com" , Some( Method::Playwright ) ) ).unwrap();
		assert_eq!( learned() , Some( Method::Playwright ) );
		store.write( |tx| reset( tx , "example.com" ) ).unwrap();
		assert_eq!( learned() , None );
		store.write( |tx| learn( tx , "www.example.com" , Some( Method::Html ) ) ).unwrap();
		assert_eq!( learned() , None );
	}

	#[test]
	fn a_method_has_one_name() {
		for method in crate::reader::LADDER {
			assert_eq!( serde_json::to_value( method ).unwrap() , method.name() );
		}
	}

	#[test]
	fn a_selector_that_cannot_be_read_is_refused() {
		let ( _folder , store ) = store();
		assert!( store.write( |tx| save( tx , "example.com" , drop_rule( "div[" ) ) ).is_err() );
		assert!( store.write( |tx| save( tx , "not a host" , Change::default() ) ).is_err() );
	}

	#[test]
	fn the_apps_own_rules_can_be_read() {
		for site in built_in() {
			assert!( selectors( "drop" , site.drop ).is_ok() );
			assert_eq!( clean_host( &site.site ).unwrap() , site.site );
		}
	}
}
