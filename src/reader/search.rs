//! Web search, through the SearXNG beside the worker (docker/searxng.yml).

use std::time::Duration;

use macros::schema;
use serde_json::Value;
use url::Url;

use crate::config::{ Config , IN_CONTAINER };
use crate::errors::{ Result , conflict };

const PATIENCE: Duration = Duration::from_secs( 25 );
const MAX_SNIPPET: usize = 500;

#[schema]
pub enum SearchKind {
	General,
	News,
	Science,
	It,
	Videos,
}

#[schema]
pub enum SearchAge {
	Day,
	Week,
	Month,
	Year,
}

#[schema]
pub struct SearchResult {
	pub title: String,
	/// Give this to open_page to read the page itself.
	pub url: String,
	/// A line or two of the page, as the search engine shows it.
	pub snippet: String,
	/// When it was published, if the search engine says.
	pub published: String,
	/// The search engines that found it. More of them is a better sign.
	pub engines: Vec<String>,
}

#[derive( Default )]
pub struct Found {
	pub results: Vec<SearchResult>,
	/// What a search engine answered by itself, such as a sum or a definition.
	pub answers: Vec<String>,
	pub suggestions: Vec<String>,
	pub warnings: Vec<String>,
}

fn address( config: &Config ) -> Option<String> {
	let set = config.reader.search_url.trim().trim_end_matches( '/' );
	if !set.is_empty() {
		return Some( set.to_string() );
	}
	( IN_CONTAINER && config.docker.worker ).then( || format!( "http://{}-search:8080" , config.docker.container ) )
}

pub fn search( config: &Config , words: &str , page: u64 , kind: SearchKind , age: Option<SearchAge> ) -> Result<Found> {
	let address = address( config ).ok_or_else( || conflict( "web search is not running" ) )?;
	let language = config.reader.accept_language.split( [ ',' , ';' ] ).next().unwrap_or_default().trim();
	let page = page.to_string();
	let mut asked = vec![
		( "q" , words ),
		( "format" , "json" ),
		( "pageno" , &page ),
		( "language" , if language.is_empty() { "all" } else { language } ),
		( "categories" , match kind {
			SearchKind::General => "general",
			SearchKind::News => "news",
			SearchKind::Science => "science",
			SearchKind::It => "it",
			SearchKind::Videos => "videos",
		} ),
	];
	if let Some( age ) = age {
		asked.push( ( "time_range" , match age {
			SearchAge::Day => "day",
			SearchAge::Week => "week",
			SearchAge::Month => "month",
			SearchAge::Year => "year",
		} ) );
	}
	let url = Url::parse_with_params( &format!( "{address}/search" ) , &asked )?;
	let said: Value = tokio::runtime::Handle::current().block_on( async {
		let client = reqwest::Client::builder().no_proxy().timeout( PATIENCE ).build()?;
		let reply = client.get( url ).send().await.map_err( |_| conflict( "the search engine did not answer" ) )?;
		let bytes = reply.bytes().await.map_err( |_| conflict( "the search engine broke off" ) )?;
		Ok::<Value , anyhow::Error>( serde_json::from_slice( &bytes ).map_err( |_| conflict( "the search engine's answer could not be read" ) )? )
	} )?;
	Ok( shown( &said ) )
}

fn shown( said: &Value ) -> Found {
	let rows = |name: &str| said[ name ].as_array().map( Vec::as_slice ).unwrap_or_default();
	let text = |value: &Value| value.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join( " " );
	let results = rows( "results" ).iter().filter( |row| row[ "url" ].as_str().is_some_and( |url| url.starts_with( "http" ) ) );
	let silent: Vec<String> = rows( "unresponsive_engines" ).iter().map( |row| format!( "{} ({})" , text( &row[ 0 ] ) , text( &row[ 1 ] ) ) ).collect();
	Found {
		results: results
			.map( |row| SearchResult {
				title: text( &row[ "title" ] ),
				url: text( &row[ "url" ] ),
				snippet: text( &row[ "content" ] ).chars().take( MAX_SNIPPET ).collect(),
				published: text( &row[ "publishedDate" ] ),
				engines: row[ "engines" ].as_array().map( Vec::as_slice ).unwrap_or_default().iter().map( text ).collect(),
			} )
			.collect(),
		answers: rows( "answers" ).iter().map( |row| text( if row.is_object() { &row[ "answer" ] } else { row } ) ).filter( |row| !row.is_empty() ).collect(),
		suggestions: rows( "suggestions" ).iter().map( text ).collect(),
		warnings: if silent.is_empty() { Vec::new() } else { vec![ format!( "these search engines did not answer: {}" , silent.join( ", " ) ) ] },
	}
}

#[cfg( test )]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn an_answer_is_read() {
		let found = shown( &json!( {
			"results": [
				{ "url": "https://a.test/" , "title": " A  page " , "content": "Some\nwords" , "engines": [ "bing" , "brave" ] , "publishedDate": null },
				{ "url": "magnet:?x" , "title": "Not a page" },
			],
			"answers": [ { "answer": "42" } , "43" ],
			"suggestions": [ "more" ],
			"unresponsive_engines": [ [ "qwant" , "access denied" ] ],
		} ) );
		assert_eq!( found.results.len() , 1 );
		assert_eq!( ( found.results[ 0 ].title.as_str() , found.results[ 0 ].snippet.as_str() ) , ( "A page" , "Some words" ) );
		assert_eq!( found.answers , [ "42" , "43" ] );
		assert_eq!( found.warnings , [ "these search engines did not answer: qwant (access denied)" ] );
	}
}
