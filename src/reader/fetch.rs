//! One plain HTTP fetch of a public page. Every address is checked, on every
//! redirect, so nothing on this machine or its network can be reached.

use std::collections::{ HashMap , VecDeque };
use std::net::{ IpAddr , SocketAddr };
use std::sync::{ Arc , LazyLock , Mutex , PoisonError };
use std::time::{ Duration , Instant };

use reqwest::header::{ ACCEPT , ACCEPT_LANGUAGE , CONTENT_TYPE , LOCATION , RETRY_AFTER };
use url::{ Host , Url };

use crate::config::Config;
use crate::errors::{ Refusal , Result , conflict , invalid_field , not_found , refuse };
use crate::models::webhooks::blocked;

const MAX_REDIRECTS: usize = 10;
const MAX_URL: usize = 4000;
const PAGE_TYPES: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,text/plain;q=0.8,*/*;q=0.5";

/// What came back, after redirects.
pub struct Fetched {
	pub url: Url,
	pub media_type: String,
	pub charset: Option<String>,
	pub body: Vec<u8>,
	/// The body was longer than `reader.max_page_bytes`, and the rest is gone.
	pub is_cut: bool,
}

impl Fetched {
	pub fn new( url: Url , content_type: &str , body: Vec<u8> , is_cut: bool ) -> Fetched {
		let ( media_type , charset ) = split_type( content_type );
		Fetched { url , media_type , charset , body , is_cut }
	}
}

/// Reads an address as a person says it: a missing scheme means https, and the
/// part after `#` is dropped.
pub fn parse_url( raw: &str ) -> Result<Url , Refusal> {
	let bad = || invalid_field( "url" , "url must be a full web address, such as https://example.com/page" );
	let raw = raw.trim();
	if raw.is_empty() || raw.len() > MAX_URL {
		return Err( bad() );
	}
	let full = if raw.contains( "://" ) { raw.to_string() } else { format!( "https://{raw}" ) };
	let mut url = Url::parse( &full ).map_err( |_| bad() )?;
	url.set_fragment( None );
	check( &url )?;
	Ok( url )
}

fn private() -> Refusal {
	invalid_field( "url" , "that address is private: only public websites can be read" )
}

fn check( url: &Url ) -> Result<() , Refusal> {
	if !matches!( url.scheme() , "http" | "https" ) {
		return Err( invalid_field( "url" , "url must start with http:// or https://" ) );
	}
	if !url.username().is_empty() || url.password().is_some() {
		return Err( invalid_field( "url" , "url must not hold a username or password" ) );
	}
	let is_private = match url.host() {
		None => true,
		Some( Host::Domain( name ) ) => {
			let name = name.trim_end_matches( '.' );
			!name.contains( '.' ) || name.ends_with( ".localhost" ) || name.ends_with( ".local" )
				|| name.ends_with( ".internal" )
		}
		Some( Host::Ipv4( address ) ) => blocked( IpAddr::V4( address ) ),
		Some( Host::Ipv6( address ) ) => blocked( IpAddr::V6( address ) ),
	};
	if is_private { Err( private() ) } else { Ok( () ) }
}

/// Keeps only public addresses, so the address checked is the one dialled.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
	fn resolve( &self , name: reqwest::dns::Name ) -> reqwest::dns::Resolving {
		let host = name.as_str().to_string();
		Box::pin( async move {
			let found = tokio::net::lookup_host( ( host.as_str() , 0 ) ).await?;
			let allowed: Vec<SocketAddr> = found.filter( |found| !blocked( found.ip() ) ).collect();
			if allowed.is_empty() {
				return Err( private().into() );
			}
			let addresses: reqwest::dns::Addrs = Box::new( allowed.into_iter() );
			Ok( addresses )
		} )
	}
}

static RECENT: LazyLock<Mutex<HashMap<String , VecDeque<Instant>>>> = LazyLock::new( Mutex::default );

/// Counts one request to a site, or refuses when the last minute is full.
fn take_turn( host: &str , per_minute: usize ) -> Result<() , Refusal> {
	let minute = Duration::from_secs( 60 );
	let now = Instant::now();
	let mut recent = RECENT.lock().unwrap_or_else( PoisonError::into_inner );
	recent.retain( |_ , times| {
		times.retain( |time| now.duration_since( *time ) < minute );
		!times.is_empty()
	} );
	let times = recent.entry( host.to_string() ).or_default();
	if times.len() >= per_minute {
		let wait = times.front().map_or( 60 , |first| 60 - now.duration_since( *first ).as_secs().min( 59 ) );
		let message = format!( "{host} was read {per_minute} times in the last minute; try again in {wait} s" );
		return Err( refuse( 429 , message ).retry_after( wait ) );
	}
	times.push_back( now );
	Ok( () )
}

pub fn user_agent( config: &Config ) -> String {
	let contact = config.reader.contact.trim();
	if contact.is_empty() {
		config.reader.user_agent.clone()
	} else {
		format!( "{} ({contact})" , config.reader.user_agent )
	}
}

/// Checks an address another tool is about to read, and counts it.
pub fn begin( config: &Config , url: &Url ) -> Result<()> {
	check( url )?;
	take_turn( url.host_str().unwrap_or_default() , config.reader.requests_per_minute as usize )?;
	Ok( () )
}

/// Fetches a page. It blocks, so call it from a handler and never from async
/// code.
pub fn fetch( config: &Config , url: &Url ) -> Result<Fetched> {
	tokio::runtime::Handle::current().block_on( fetch_page( config , url.clone() ) )
}

async fn fetch_page( config: &Config , mut url: Url ) -> Result<Fetched> {
	let settings = &config.reader;
	let client = reqwest::Client::builder()
		.no_proxy()
		.redirect( reqwest::redirect::Policy::none() )
		.timeout( Duration::from_secs( settings.timeout_seconds as u64 ) )
		.cookie_store( true )
		.user_agent( user_agent( config ) )
		.dns_resolver( Arc::new( PublicOnly ) )
		.build()?;
	for _ in 0..=MAX_REDIRECTS {
		check( &url )?;
		let host = url.host_str().unwrap_or_default().to_string();
		take_turn( &host , settings.requests_per_minute as usize )?;
		let sent = client
			.get( url.clone() )
			.header( ACCEPT , PAGE_TYPES )
			.header( ACCEPT_LANGUAGE , &settings.accept_language )
			.send()
			.await;
		let mut reply = sent.map_err( |err| unreachable( &host , &err ) )?;
		if reply.status().is_redirection()
			&& let Some( target ) = reply.headers().get( LOCATION )
		{
			let target = String::from_utf8_lossy( target.as_bytes() ).into_owned();
			url = url.join( &target ).map_err( |_| conflict( format!( "{host} redirected to a broken address" ) ) )?;
			url.set_fragment( None );
			continue;
		}
		if !reply.status().is_success() {
			let wait = reply.headers().get( RETRY_AFTER ).and_then( |value| value.to_str().ok() ).and_then( |value| value.parse::<u64>().ok() );
			return Err( refused( &host , reply.status().as_u16() , wait ).into() );
		}
		let content_type = reply
			.headers()
			.get( CONTENT_TYPE )
			.and_then( |value| value.to_str().ok() )
			.unwrap_or_default()
			.to_string();
		let limit = settings.max_page_bytes as usize;
		let mut body = Vec::new();
		let mut is_cut = false;
		while let Some( chunk ) = reply.chunk().await.map_err( |err| unreachable( &host , &err ) )? {
			let room = limit - body.len();
			body.extend_from_slice( &chunk[ ..chunk.len().min( room ) ] );
			if chunk.len() > room {
				is_cut = true;
				break;
			}
		}
		return Ok( Fetched::new( url , &content_type , body , is_cut ) );
	}
	Err( conflict( format!( "the page redirected more than {MAX_REDIRECTS} times" ) ).into() )
}

fn split_type( content_type: &str ) -> ( String , Option<String> ) {
	let mut pieces = content_type.split( ';' );
	let media_type = pieces.next().unwrap_or_default().trim().to_ascii_lowercase();
	let charset = pieces.find_map( |piece| {
		let ( name , value ) = piece.split_once( '=' )?;
		name.trim().eq_ignore_ascii_case( "charset" ).then( || value.trim().trim_matches( '"' ).to_string() )
	} );
	( media_type , charset )
}

/// Our own refusal from the resolver, or what went wrong in plain words.
fn unreachable( host: &str , err: &reqwest::Error ) -> Refusal {
	let mut source = std::error::Error::source( err );
	while let Some( inner ) = source {
		if let Some( refusal ) = inner.downcast_ref::<Refusal>() {
			return refusal.clone();
		}
		source = inner.source();
	}
	let what = if err.is_timeout() {
		"took too long to answer"
	} else if err.is_connect() {
		"could not be reached: check the address"
	} else {
		"broke off while answering"
	};
	conflict( format!( "{host} {what}" ) )
}

/// What a site's error status means, in plain words.
pub fn refused( host: &str , status: u16 , wait: Option<u64> ) -> Refusal {
	let refusal = match status {
		404 | 410 => not_found( format!( "{host} has no such page (it answered {status})" ) ),
		401 | 402 => conflict( format!( "{host} wants a login or payment for this page (it answered {status})" ) ),
		403 | 406 | 451 => conflict( format!( "{host} refuses automated readers (it answered {status})" ) ),
		429 | 503 => conflict( format!( "{host} is busy or limiting us (it answered {status}); try again later" ) ),
		_ => conflict( format!( "{host} answered with an error ({status})" ) ),
	};
	let refusal = refusal.with( "site_status" , status );
	match wait {
		Some( seconds ) => refusal.with( "site_retry_after" , seconds ),
		None => refusal,
	}
}

#[cfg( test )]
mod tests {
	use super::*;

	#[test]
	fn an_address_is_read_as_people_say_it() {
		assert_eq!( parse_url( " example.com/a#b " ).unwrap().as_str() , "https://example.com/a" );
		assert_eq!( parse_url( "http://example.com" ).unwrap().as_str() , "http://example.com/" );
		assert!( parse_url( "" ).is_err() );
		assert!( parse_url( "file:///etc/passwd" ).is_err() );
		assert!( parse_url( "https://me:secret@example.com" ).is_err() );
	}

	#[test]
	fn nothing_private_is_read() {
		for address in [
			"http://localhost:8080",
			"http://127.0.0.1",
			"http://2130706433",
			"http://0x7f.1",
			"http://10.0.0.5",
			"http://169.254.169.254/latest",
			"http://100.64.1.1",
			"http://[::1]",
			"http://[::ffff:127.0.0.1]",
			"http://printer.local",
			"http://intranet",
		] {
			assert!( parse_url( address ).is_err() , "{address}" );
		}
	}

	#[test]
	fn a_content_type_has_two_pieces() {
		let found = split_type( "Text/HTML; Charset=\"iso-8859-1\"" );
		assert_eq!( found , ( "text/html".into() , Some( "iso-8859-1".into() ) ) );
	}

	#[test]
	fn a_site_is_not_asked_too_often() {
		assert!( take_turn( "turns.test" , 2 ).is_ok() );
		assert!( take_turn( "turns.test" , 2 ).is_ok() );
		assert_eq!( take_turn( "turns.test" , 2 ).unwrap_err().status , 429 );
		assert!( take_turn( "other.test" , 2 ).is_ok() );
	}
}
