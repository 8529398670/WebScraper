//! Wikis that run MediaWiki, through their own API: the article without the
//! page around it, and the list of sections it should have.

use macros::schema;
use serde_json::Value;
use url::Url;

use super::fetch;
use super::html::{ self , Extracted , Rules };
use crate::config::Config;
use crate::errors::{ Result , conflict , invalid_field , not_found };

pub struct Article {
	pub url: Url,
	pub extracted: Extracted,
	/// Sections the wiki lists that are not in what was read.
	pub missing: Vec<String>,
}

/// The article an address is for, when it is for one and not an old version or
/// an edit page.
pub fn title_of( url: &Url ) -> Option<String> {
	let decode = |text: &str| percent_encoding::percent_decode_str( text ).decode_utf8().ok().map( |text| text.replace( '_' , " " ) );
	let mut title = None;
	for ( name , value ) in url.query_pairs() {
		match name.as_ref() {
			"title" => title = Some( value.replace( '_' , " " ) ),
			"action" if value == "view" => {}
			"oldid" | "diff" | "action" | "curid" => return None,
			_ => {}
		}
	}
	title.or_else( || url.path().strip_prefix( "/wiki/" ).and_then( decode ) ).filter( |title| !title.is_empty() )
}

/// The desktop site of a wiki's mobile address: en.m.wikipedia.org.
fn api( url: &Url ) -> Result<Url> {
	let host = url.host_str().unwrap_or_default().replacen( ".m." , "." , 1 );
	Ok( Url::parse( &format!( "https://{host}/w/api.php" ) )? )
}

fn ask( config: &Config , mut api: Url , asked: &[ ( &str , &str ) ] ) -> Result<Value> {
	api.query_pairs_mut().extend_pairs( asked ).extend_pairs( [ ( "format" , "json" ) , ( "formatversion" , "2" ) ] );
	let fetched = fetch::fetch( config , &api )?;
	if fetched.is_cut {
		return Err( conflict( "the wiki's answer is larger than reader.max_page_bytes" ).into() );
	}
	serde_json::from_slice( &fetched.body ).map_err( |_| conflict( "the wiki did not answer as expected" ).into() )
}

pub fn article( config: &Config , url: &Url , title: &str , rules: &Rules ) -> Result<Article> {
	let api = api( url )?;
	let answer = ask( config , api.clone() , &[
		( "action" , "parse" ),
		( "page" , title ),
		( "redirects" , "1" ),
		( "prop" , "text|sections" ),
		( "disableeditsection" , "1" ),
		( "disabletoc" , "1" ),
	] )?;
	if let Some( error ) = answer.get( "error" ) {
		let is_missing = matches!( error[ "code" ].as_str() , Some( "missingtitle" | "invalidtitle" | "pagecannotexist" ) );
		if is_missing {
			return Err( not_found( format!( "the wiki has no page called \"{title}\"" ) ).into() );
		}
		let info = error[ "info" ].as_str().unwrap_or( "no reason given" );
		return Err( conflict( format!( "the wiki could not show \"{title}\": {info}" ) ).into() );
	}
	let page = &answer[ "parse" ];
	let ( Some( text ) , Some( name ) ) = ( page[ "text" ].as_str() , page[ "title" ].as_str() ) else {
		return Err( conflict( "the wiki did not answer as expected" ).into() );
	};
	let mut address = api;
	address.set_path( &format!( "/wiki/{}" , name.replace( ' ' , "_" ) ) );
	let mut extracted = html::extract( text , &address , rules );
	extracted.title = name.to_string();
	extracted.needs_javascript = false;
	if let Some( language ) = address.host_str().and_then( |host| host.split( '.' ).next() ) {
		extracted.language = language.to_string();
	}
	let missing = missing( page[ "sections" ].as_array().map_or( &[] , Vec::as_slice ) , &extracted );
	Ok( Article { url: address , extracted , missing } )
}

/// Compares titles by their letters alone, since a wiki lists them as HTML.
fn missing( listed: &[ Value ] , extracted: &Extracted ) -> Vec<String> {
	let letters = |text: &str| text.chars().filter( |letter| letter.is_alphanumeric() ).collect::<String>().to_lowercase();
	let have: Vec<String> = extracted.sections.iter().map( |section| letters( &section.title ) ).collect();
	let titles = listed.iter().filter_map( |section| section[ "line" ].as_str() );
	let titles = titles.map( |line| scraper::Html::parse_fragment( line ).root_element().text().collect::<String>() );
	titles.filter( |title| !have.contains( &letters( title ) ) ).collect()
}

/// A page a wiki's search found.
#[schema( name = "WikipediaResult" )]
pub struct Found {
	pub title: String,
	pub url: String,
	/// A line of the page around the words.
	pub snippet: String,
	/// How long the article is, in words.
	pub words: u64,
}

pub fn search( config: &Config , language: &str , words: &str , limit: u64 ) -> Result<Vec<Found>> {
	let is_code = !language.is_empty() && language.len() <= 12 && language.chars().all( |letter| letter.is_ascii_lowercase() || letter == '-' );
	if !is_code || language.starts_with( '-' ) || language.ends_with( '-' ) {
		return Err( invalid_field( "language" , "language must be a Wikipedia language code, such as en" ).into() );
	}
	let site = Url::parse( &format!( "https://{language}.wikipedia.org/" ) )?;
	let limit = limit.to_string();
	let answer = ask( config , api( &site )? , &[
		( "action" , "query" ),
		( "list" , "search" ),
		( "srsearch" , words ),
		( "srlimit" , &limit ),
	] )?;
	let Some( rows ) = answer[ "query" ][ "search" ].as_array() else {
		let info = answer[ "error" ][ "info" ].as_str().unwrap_or( "no reason given" );
		return Err( conflict( format!( "Wikipedia could not search: {info}" ) ).into() );
	};
	let found = rows.iter().filter_map( |row| {
		let title = row[ "title" ].as_str()?;
		let mut url = site.clone();
		url.set_path( &format!( "/wiki/{}" , title.replace( ' ' , "_" ) ) );
		let snippet = scraper::Html::parse_fragment( row[ "snippet" ].as_str().unwrap_or_default() );
		Some( Found {
			title: title.to_string(),
			url: url.to_string(),
			snippet: snippet.root_element().text().collect::<String>().split_whitespace().collect::<Vec<_>>().join( " " ),
			words: row[ "wordcount" ].as_u64().unwrap_or_default(),
		} )
	} );
	Ok( found.collect() )
}

#[cfg( test )]
mod tests {
	use super::*;
	use serde_json::json;

	fn title( url: &str ) -> Option<String> {
		title_of( &Url::parse( url ).unwrap() )
	}

	#[test]
	fn an_article_is_known_by_its_address() {
		assert_eq!( title( "https://en.wikipedia.org/wiki/World_War_II" ).as_deref() , Some( "World War II" ) );
		assert_eq!( title( "https://fr.wikipedia.org/wiki/%C3%89t%C3%A9" ).as_deref() , Some( "\u{c9}t\u{e9}" ) );
		assert_eq!( title( "https://en.wikipedia.org/w/index.php?title=Dog&action=view" ).as_deref() , Some( "Dog" ) );
		assert_eq!( title( "https://en.wikipedia.org/w/index.php?title=Dog&oldid=5" ) , None );
		assert_eq!( title( "https://www.wikipedia.org/" ) , None );
	}

	#[test]
	fn a_mobile_address_uses_the_same_api() {
		let url = Url::parse( "https://en.m.wikipedia.org/wiki/Dog" ).unwrap();
		assert_eq!( api( &url ).unwrap().as_str() , "https://en.wikipedia.org/w/api.php" );
	}

	#[test]
	fn a_lost_section_is_noticed() {
		let page = html::extract( "<h2>Early <i>life</i></h2>a" , &Url::parse( "https://e.org" ).unwrap() , &Rules::default() );
		let listed = [ json!( { "line": "<b>Early</b> life" } ) , json!( { "line": "Death &amp; legacy" } ) ];
		assert_eq!( missing( &listed , &page ) , [ "Death & legacy" ] );
	}
}
