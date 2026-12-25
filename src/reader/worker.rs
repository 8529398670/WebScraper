//! The browser worker, a container beside this one: it fetches a page with one
//! named tool and answers its HTML. It has no database, no key and no account.

use std::io::{ self , Read };
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;

use crate::config::{ Config , IN_CONTAINER };
use crate::errors::{ Result , conflict };

/// Longer than the slowest tool may take, with a wait for its turn.
const PATIENCE: Duration = Duration::from_secs( 200 );

/// What the worker answers. A tool gives `html`, or a `body` as it came.
#[derive( Debug , Default , Deserialize )]
#[serde( default )]
pub struct Answer {
	pub error: Option<String>,
	pub url: String,
	pub status: Option<u16>,
	pub content_type: String,
	pub html: Option<String>,
	pub body: Option<String>,
	pub notes: Vec<String>,
	pub is_cut: bool,
}

/// Where the worker is, or `None` when there is none.
fn address( config: &Config ) -> Option<String> {
	let set = config.reader.worker_url.trim().trim_end_matches( '/' );
	if !set.is_empty() {
		return Some( set.to_string() );
	}
	( IN_CONTAINER && config.docker.worker ).then( || format!( "http://{}-worker:8100" , config.docker.container ) )
}

pub fn is_there( config: &Config ) -> bool {
	address( config ).is_some()
}

fn token() -> Result<String> {
	let file = if IN_CONTAINER { "/app/config/worker.token" } else { ".run/worker.token" };
	let text = std::fs::read_to_string( file ).map_err( |_| conflict( "the browser worker's token file is missing" ) )?;
	Ok( text.trim().to_string() )
}

fn ask( config: &Config , job: serde_json::Value ) -> Result<Answer> {
	send( config , "read" , job )
}

pub fn send<T: serde::de::DeserializeOwned>( config: &Config , path: &str , job: serde_json::Value ) -> Result<T> {
	let address = address( config ).ok_or_else( || conflict( "the browser worker is not running" ) )?;
	let token = token()?;
	tokio::runtime::Handle::current().block_on( async {
		let client = reqwest::Client::builder().no_proxy().timeout( PATIENCE ).build()?;
		let sent = client.post( format!( "{address}/{path}" ) ).bearer_auth( token ).body( job.to_string() ).send().await;
		let reply = sent.map_err( |_| conflict( "the browser worker did not answer" ) )?;
		let bytes = reply.bytes().await.map_err( |_| conflict( "the browser worker broke off" ) )?;
		let answer: T = serde_json::from_slice( &bytes ).map_err( |_| conflict( "the browser worker's answer could not be read" ) )?;
		Ok( answer )
	} )
}

/// A file of a finished task, as it arrives.
pub struct Arriving {
	reply: reqwest::Response,
	piece: bytes::Bytes,
}

impl Read for Arriving {
	fn read( &mut self , into: &mut [ u8 ] ) -> io::Result<usize> {
		while self.piece.is_empty() {
			match tokio::runtime::Handle::current().block_on( self.reply.chunk() ).map_err( io::Error::other )? {
				Some( piece ) => self.piece = piece,
				None => return Ok( 0 ),
			}
		}
		let count = into.len().min( self.piece.len() );
		into[ ..count ].copy_from_slice( &self.piece.split_to( count ) );
		Ok( count )
	}
}

pub fn file( config: &Config , id: &str , name: &str ) -> Result<Arriving> {
	let address = address( config ).ok_or_else( || conflict( "the browser worker is not running" ) )?;
	let token = token()?;
	tokio::runtime::Handle::current().block_on( async {
		// No limit on the whole: a video takes as long as it takes.
		let client = reqwest::Client::builder().no_proxy().read_timeout( Duration::from_secs( 60 ) ).build()?;
		let sent = client.post( format!( "{address}/tasks/file" ) ).bearer_auth( token ).body( json!( { "id": id , "name": name } ).to_string() ).send().await;
		let reply = sent.map_err( |_| conflict( "the browser worker did not answer" ) )?;
		if !reply.status().is_success() {
			return Err( conflict( "the browser worker no longer has the file" ).into() );
		}
		Ok( Arriving { reply , piece: bytes::Bytes::new() } )
	} )
}

/// One action in the live browser.
pub fn live( config: &Config , job: serde_json::Value ) -> Result<serde_json::Value> {
	send( config , "live" , job )
}

/// Reads one address with one tool.
pub fn read( config: &Config , method: &str , url: &str ) -> Result<Answer> {
	ask( config , json!( {
		"method": method,
		"url": url,
		"accept_language": config.reader.accept_language,
		"max_bytes": config.reader.max_page_bytes,
	} ) )
}

/// The text of a PDF the server has already fetched.
pub fn pdf( config: &Config , url: &str , body: &[ u8 ] ) -> Result<Answer> {
	ask( config , json!( { "method": "pdf" , "url": url , "body": STANDARD.encode( body ) } ) )
}
