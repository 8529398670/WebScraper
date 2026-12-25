//! The live browser, as the server sees it: whose it is, and where the things
//! on its screen were when they were last shown.

use std::collections::HashMap;
use std::sync::{ LazyLock , Mutex };

use serde_json::{ Value , json };

use super::{ held , worker };
use crate::config::Config;
use crate::errors::{ Result , conflict , invalid_field };

static PLACES: LazyLock<Mutex<HashMap<String , Vec<( i64 , i64 )>>>> = LazyLock::new( Mutex::default );

/// Sends one action, and keeps where each element is for the next.
pub fn ask( config: &Config , who: &str , mut job: Value ) -> Result<Value> {
	job[ "who" ] = json!( who );
	job[ "accept_language" ] = json!( config.reader.accept_language );
	let said = worker::live( config , job )?;
	if let Some( error ) = said[ "error" ].as_str() {
		let code = match said[ "code" ].as_str() {
			Some( "busy" ) => "browser_busy",
			Some( "closed" ) => "browser_closed",
			_ => "browser_failed",
		};
		return Err( conflict( error ).code( code ).into() );
	}
	let elements = said[ "elements" ].as_array().map( Vec::as_slice ).unwrap_or_default();
	let places = elements.iter().map( |one| ( one[ "x" ].as_i64().unwrap_or( 0 ) , one[ "y" ].as_i64().unwrap_or( 0 ) ) ).collect();
	held( &PLACES ).insert( who.to_string() , places );
	Ok( said )
}

pub fn place( who: &str , number: u64 ) -> Result<( i64 , i64 )> {
	let places = held( &PLACES );
	let found = number.checked_sub( 1 ).and_then( |at| places.get( who )?.get( at as usize ).copied() );
	found.ok_or_else( || invalid_field( "element" , "that number is not in the last answer; look again" ).into() )
}

/// The page the window shows, whole. It goes there first if it is elsewhere.
pub fn read( config: &Config , who: &str , url: &str ) -> Result<worker::Answer> {
	let at = ask( config , who , json!( { "action": "look" } ) )?;
	let same = |a: &str , b: &str| a.split( '#' ).next().map( |a| a.trim_end_matches( '/' ).to_string() ) == b.split( '#' ).next().map( |b| b.trim_end_matches( '/' ).to_string() );
	if !same( at[ "url" ].as_str().unwrap_or_default() , url ) {
		ask( config , who , json!( { "action": "goto" , "url": url } ) )?;
	}
	Ok( serde_json::from_value( ask( config , who , json!( { "action": "read" } ) )? )? )
}
