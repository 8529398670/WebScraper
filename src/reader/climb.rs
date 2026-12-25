//! Reading a page the simplest way that works. Each method is tried in turn,
//! from one plain request up to looking at the page and reading the picture.
//! How each one did is remembered for the site, and the next page begins with
//! what has worked there.

use std::time::{ Duration , Instant };

use serde::{ Deserialize , Serialize };

use super::{ Request , Shape , fetch , html , live , plain , rules , sources , wiki , worker };
use crate::errors::{ Refusal , Result , as_refusal , conflict };
use crate::models::sites::{ Attempt , Learned , Method , Site };
use html::Extracted;
use url::Url;

/// The order, lightest first. The other methods are options: a site's rules or
/// a request can name them.
pub const LADDER: &[ Method ] = &[
	Method::Html,
	Method::CurlCffi,
	Method::Lightpanda,
	Method::Playwright,
	Method::Patchright,
	Method::Camoucat,
	Method::Desktop,
	Method::Ocr,
];

/// In a page's own scripts, these load more of it as it is scrolled.
const SCROLL_LOADERS: &[ &str ] = &[ "intersectionobserver" , ".scroll(" , "onscroll" , "'scroll'" , "\"scroll\"" , "infinite-scroll" , "infinitescroll" ];

/// No further method is begun after this long.
const LONG_ENOUGH: Duration = Duration::from_secs( 240 );
/// A page with a CAPTCHA and more text than this is a page with a form on it.
const CAPTCHA_PAGE: usize = 1500;
const CAPTCHAS: &[ &str ] = &[
	"g-recaptcha",
	"h-captcha",
	"hcaptcha.com/1/api.js",
	"cf-turnstile",
	"px-captcha",
	"captcha-delivery.com",
	"arkoselabs.com",
	"amzn-captcha",
	"/errors/validatecaptcha",
];

/// One method that did not give the page, and why.
#[derive( Debug , Clone , PartialEq , Serialize , Deserialize )]
pub struct Tried {
	pub method: Method,
	pub why: String,
}

/// A page's words, however they were come by.
pub struct Found {
	pub url: Url,
	pub extracted: Extracted,
	pub method: &'static str,
	pub warnings: Vec<String>,
	pub is_cut: bool,
	pub tried: Vec<Tried>,
	/// How each method that was tried did, the one that gave the page included.
	pub attempts: Vec<Attempt>,
}

/// The methods to try, in order.
#[derive( Debug , PartialEq )]
pub struct Plan {
	pub methods: Vec<Method>,
	pub kind: PlanKind,
}

#[derive( Debug , Clone , Copy , PartialEq , Eq )]
pub enum PlanKind {
	/// One method, named by the request or the site's rules, or the only one there is.
	Named,
	/// What has worked on the site first, then the rest of the ladder.
	Learned,
	/// The whole ladder from the bottom, which finds a simpler way if there is one.
	Ladder,
}

enum Outcome {
	/// The page, as far as can be told.
	Whole( Found ),
	/// Some of it, or a page that says little. The text is what its length is.
	Thin( Found , usize , &'static str ),
	/// A person has to do something first.
	Stopped( Refusal ),
}

fn letters( extracted: &Extracted ) -> usize {
	extracted.sections.iter().flat_map( |section| &section.blocks ).map( |block| block.chars().count() ).sum()
}

fn has_captcha( page: &str , letters: usize ) -> bool {
	let page = page.to_ascii_lowercase();
	letters < CAPTCHA_PAGE && CAPTCHAS.iter().any( |mark| page.contains( mark ) )
}

fn captcha( url: &Url ) -> Refusal {
	let host = url.host_str().unwrap_or_default();
	conflict( format!( "{host} is showing a CAPTCHA, which only a person can answer. They can open the page on this app's Browser screen, answer it, and then have it read with method live" ) ).code( "captcha" )
}

/// What to try for this request, by its own choice, the site's rules, then what
/// the site has taught.
pub fn plan( request: &Request , site: &Site , learned: Option<&Learned> ) -> Plan {
	let named = request.method.filter( |method| *method != Method::Auto ).or( ( site.method != Method::Auto ).then_some( site.method ) );
	if let Some( method ) = named
		&& request.method != Some( Method::Auto )
	{
		return Plan { methods: vec![ method ] , kind: PlanKind::Named };
	}
	if !worker::is_there( &request.config ) {
		return Plan { methods: vec![ Method::Html ] , kind: PlanKind::Named };
	}
	order( learned )
}

/// The ladder, with what has worked on the site moved to the front.
fn order( learned: Option<&Learned> ) -> Plan {
	let mut methods = learned.filter( |learned| !learned.is_due_a_check() ).map( Learned::proven ).unwrap_or_default();
	let kind = if methods.is_empty() { PlanKind::Ladder } else { PlanKind::Learned };
	for step in LADDER {
		if !methods.contains( step ) {
			methods.push( *step );
		}
	}
	Plan { methods , kind }
}

/// Goes up the plan until a method gives the page. `say` is told each step.
pub fn climb( request: &Request , site: &Site , plan: &[ Method ] , say: &dyn Fn( Method ) ) -> Result<Found> {
	let began = Instant::now();
	let mut tried: Vec<Tried> = Vec::new();
	let mut best: Option<( Found , usize )> = None;
	let mut attempts: Vec<Attempt> = Vec::new();
	// The last full browser that saw little: how much, and its place in attempts.
	let mut last_drawn: Option<( usize , usize )> = None;
	for method in plan {
		if began.elapsed() > LONG_ENOUGH {
			tried.push( Tried { method: *method , why: "not tried: the page had already taken 4 minutes".into() } );
			break;
		}
		say( *method );
		let started = Instant::now();
		let outcome = attempt( request , site , *method );
		attempts.push( Attempt { method: *method , worked: matches!( outcome , Ok( Outcome::Whole( _ ) ) ) , ms: started.elapsed().as_millis() as u64 } );
		let why = match outcome {
			Ok( Outcome::Whole( found ) ) => return Ok( Found { tried , attempts , ..found } ),
			Ok( Outcome::Stopped( refusal ) ) => return Err( refusal.into() ),
			Ok( Outcome::Thin( found , length , why ) ) => {
				// Two browsers that see the same words have seen all there are.
				let agrees = last_drawn.filter( |( last , _ )| length > 0 && last.abs_diff( length ) * 10 <= length );
				if method.draws() {
					let this = attempts.len() - 1;
					last_drawn = Some( ( length , this ) );
					if let Some( ( _ , earlier ) ) = agrees {
						// Both read the page: it is only short.
						attempts[ earlier ].worked = true;
						attempts[ this ].worked = true;
						return Ok( Found { tried , attempts , is_cut: false , ..found } );
					}
				}
				if best.as_ref().is_none_or( |( _ , most )| length > *most ) {
					best = Some( ( found , length ) );
				}
				why.to_string()
			}
			Err( err ) => {
				let Some( refusal ) = as_refusal( &err ) else {
					tracing_note( *method , &err );
					tried.push( Tried { method: *method , why: "it failed".into() } );
					continue;
				};
				// The page is not there, or the address is wrong: no tool changes that.
				let status = refusal.extra.get( "site_status" ).and_then( |value| value.as_u64() );
				if refusal.status != 409 || matches!( status , Some( 401 | 402 | 404 | 410 ) ) {
					return Err( err );
				}
				refusal.message.clone()
			}
		};
		tried.push( Tried { method: *method , why } );
	}
	if let Some( ( mut found , _ ) ) = best {
		found.is_cut = true;
		if plan.len() > 1 {
			found.warnings.push( "every method was tried and none was sure to have the whole page, so some of it may be missing".into() );
		}
		return Ok( Found { tried , attempts , ..found } );
	}
	let reasons: Vec<String> = tried.iter().map( |one| format!( "{}: {}" , one.method.name() , one.why ) ).collect();
	match reasons.as_slice() {
		[ _ ] => Err( conflict( tried[ 0 ].why.clone() ).into() ),
		_ => Err( conflict( format!( "the page could not be read. {}" , reasons.join( "; " ) ) ).code( "all_methods_failed" ).into() ),
	}
}

fn tracing_note( method: Method , err: &anyhow::Error ) {
	eprintln!( "[reader] {} failed: {err:#}" , method.name() );
}

fn attempt( request: &Request , site: &Site , method: Method ) -> Result<Outcome> {
	let rules = rules( site , request.whole_page );
	match method {
		Method::Mediawiki if !request.whole_page && let Some( title ) = wiki::title_of( &request.url ) => {
			let page = wiki::article( &request.config , &request.url , &title , &rules )?;
			let warnings = page.missing.iter().map( |title| format!( "the section \"{title}\" could not be found in the page" ) ).collect();
			let found = Found { url: page.url , extracted: page.extracted , method: "mediawiki" , warnings , is_cut: false , tried: Vec::new() , attempts: Vec::new() };
			Ok( Outcome::Whole( found ) )
		}
		Method::Auto | Method::Html | Method::Mediawiki => {
			let fetched = fetch::fetch( &request.config , &request.url )?;
			judge( request , &rules , method , fetched , Vec::new() )
		}
		_ => {
			fetch::begin( &request.config , &request.url )?;
			let answer = match method {
				Method::Live => live::read( &request.config , &request.who , request.url.as_str() )?,
				_ => worker::read( &request.config , method.name() , request.url.as_str() )?,
			};
			let fetched = from_worker( request , method , &answer )?;
			judge( request , &rules , method , fetched , answer.notes )
		}
	}
}

fn from_worker( request: &Request , method: Method , answer: &worker::Answer ) -> Result<fetch::Fetched> {
	if let Some( error ) = &answer.error {
		return Err( conflict( format!( "it failed ({error})" ) ).into() );
	}
	let url = fetch::parse_url( &answer.url ).unwrap_or_else( |_| request.url.clone() );
	let ( body , content_type ) = match ( &answer.html , &answer.body ) {
		( Some( html ) , _ ) => ( html.clone().into_bytes() , "text/html; charset=utf-8" ),
		( None , Some( body ) ) => {
			let body = base64::Engine::decode( &base64::engine::general_purpose::STANDARD , body );
			( body.map_err( |_| conflict( "the browser worker's answer could not be read" ) )? , answer.content_type.as_str() )
		}
		( None , None ) => return Err( conflict( "it gave nothing back" ).into() ),
	};
	let limit = request.config.reader.max_page_bytes as usize;
	let is_cut = answer.is_cut || body.len() > limit;
	let body = if body.len() > limit { body[ ..limit ].to_vec() } else { body };
	let fetched = fetch::Fetched::new( url , content_type , body , is_cut );
	match answer.status {
		Some( status ) if status >= 400 => {
			// The page that came with the refusal may be a CAPTCHA.
			let text = String::from_utf8_lossy( &fetched.body );
			let length = letters( &html::extract( &text , &fetched.url , &Default::default() ) );
			if has_captcha( &text , length ) {
				return Err( captcha( &fetched.url ).into() );
			}
			// A few sites send a whole page with an error status to a browser.
			if method.draws() && status != 404 && status != 410 && length > CAPTCHA_PAGE {
				return Ok( fetched );
			}
			Err( fetch::refused( fetched.url.host_str().unwrap_or_default() , status , None ).into() )
		}
		_ => Ok( fetched ),
	}
}

fn judge( request: &Request , rules: &html::Rules , method: Method , fetched: fetch::Fetched , mut warnings: Vec<String> ) -> Result<Outcome> {
	let mut is_cut = fetched.is_cut;
	if is_cut && fetched.body.len() >= request.config.reader.max_page_bytes as usize {
		let megabytes = request.config.reader.max_page_bytes / 1_000_000;
		warnings.push( format!( "the page is larger than {megabytes} MB, and the rest of it was not read" ) );
	}
	let kind = super::kind_of( &fetched );
	let text = super::decode( &fetched.body , fetched.charset.as_deref() , kind == Shape::Html );
	let mut name = method.name();
	let extracted = match kind {
		Shape::Html => {
			let found = html::extract( &text , &fetched.url , rules );
			// A page that builds itself often has its article as data already.
			let data = if found.needs_javascript { sources::article( &text ) } else { None };
			match data.filter( |data| letters( data ) > 500.max( letters( &found ) ) ) {
				Some( data ) => {
					name = "json_ld";
					Extracted { links: found.links , language: found.language , ..data }
				}
				None => found,
			}
		}
		Shape::Json => {
			name = "text";
			let shown = serde_json::from_str::<serde_json::Value>( &text ).and_then( |value| serde_json::to_string_pretty( &value ) );
			plain( shown.unwrap_or_else( |_| text.clone() ) )
		}
		Shape::Text if let Some( feed ) = sources::feed( &fetched.body , &fetched.url ) => {
			name = "feed";
			feed
		}
		Shape::Text => {
			name = "text";
			plain( text.clone() )
		}
		Shape::Pdf if !worker::is_there( &request.config ) => {
			return Err( conflict( "that address is a PDF, which needs the browser worker to read" ).code( "unsupported" ).into() );
		}
		Shape::Pdf => {
			if is_cut {
				return Err( conflict( "the PDF is larger than reader.max_page_bytes" ).into() );
			}
			name = "pdf";
			let answer = worker::pdf( &request.config , fetched.url.as_str() , &fetched.body )?;
			if let Some( error ) = answer.error {
				return Err( conflict( format!( "the PDF could not be read ({error})" ) ).into() );
			}
			warnings.extend( answer.notes );
			html::extract( &answer.html.unwrap_or_default() , &fetched.url , rules )
		}
		Shape::Other => {
			let what = if fetched.media_type.is_empty() { "an unknown file type" } else { &fetched.media_type };
			let message = format!( "that address is not a web page ({what}); pages, plain text and PDFs can be read" );
			return Ok( Outcome::Stopped( conflict( message ) ) );
		}
	};
	let length = letters( &extracted );
	if kind == Shape::Html && has_captcha( &text , length ) {
		return Ok( Outcome::Stopped( captcha( &fetched.url ) ) );
	}
	let needs_javascript = kind == Shape::Html && extracted.needs_javascript;
	if extracted.left_out > 0 && !request.whole_page && !needs_javascript {
		warnings.push( format!(
			"{} characters outside the main content (menus, sidebars, footers) were left out; set whole_page to read them too",
			extracted.left_out
		) );
	}
	let loads_more = method == Method::Lightpanda && {
		let page = text.to_ascii_lowercase();
		SCROLL_LOADERS.iter().any( |mark| page.contains( mark ) )
	};
	if method == Method::Lightpanda {
		warnings.push( "this was read without scrolling; if a list looks short, open the page again with method playwright".into() );
	}
	let why = match ( needs_javascript , method.draws() ) {
		( true , false ) => Some( "the page builds its text with JavaScript" ),
		( true , true ) => Some( "it showed very little text" ),
		_ if length == 0 => Some( "it showed no text" ),
		_ if loads_more => Some( "the page loads more as it is scrolled, which this cannot do" ),
		_ => None,
	};
	if needs_javascript && !method.draws() {
		is_cut = true;
		warnings.push( "this page builds its text with JavaScript, so most of it may be missing".into() );
	}
	let found = Found { url: fetched.url , extracted , method: name , warnings , is_cut , tried: Vec::new() , attempts: Vec::new() };
	Ok( match why {
		Some( why ) => Outcome::Thin( found , length , why ),
		None => Outcome::Whole( found ),
	} )
}

#[cfg( test )]
mod tests {
	use super::*;

	#[test]
	fn a_captcha_is_told_from_a_page_with_a_form() {
		let page = "<div class=\"g-recaptcha\"></div>";
		assert!( has_captcha( page , 40 ) );
		assert!( !has_captcha( page , 9000 ) );
		assert!( !has_captcha( "<p>What a CAPTCHA is</p>" , 40 ) );
	}

	#[test]
	fn what_worked_on_a_site_goes_first() {
		let attempt = |method , worked , ms| Attempt { method , worked , ms };
		assert_eq!( order( None ) , Plan { methods: LADDER.to_vec() , kind: PlanKind::Ladder } );
		let mut learned = Learned::new( "example.com" );
		learned.add( &[ attempt( Method::Html , false , 300 ) , attempt( Method::Playwright , true , 6000 ) ] , true );
		let plan = order( Some( &learned ) );
		assert_eq!( plan.kind , PlanKind::Learned );
		assert_eq!( plan.methods[ ..3 ] , [ Method::Playwright , Method::Html , Method::CurlCffi ] );
		assert_eq!( plan.methods.len() , LADDER.len() );
		// Nothing has been tried from the bottom yet, so a simpler way may exist.
		let mut named = Learned::new( "example.com" );
		named.add( &[ attempt( Method::Nodriver , true , 6000 ) ] , false );
		assert_eq!( order( Some( &named ) ).kind , PlanKind::Ladder );
	}

	#[test]
	fn the_ladder_goes_from_light_to_heavy() {
		assert_eq!( LADDER.first() , Some( &Method::Html ) );
		assert_eq!( LADDER.last() , Some( &Method::Ocr ) );
		let draws: Vec<bool> = LADDER.iter().map( |method| method.draws() ).collect();
		assert!( draws.is_sorted() );
	}
}
