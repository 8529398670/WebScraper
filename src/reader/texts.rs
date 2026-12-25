//! Reading a stored text file in parts, as a page is read.

use std::io::Read;

use url::Url;

use super::tasks::PAGE_MARK;
use super::{ Shape , around , decode , fetch , heading , html , kind_of , parts , plain };
use crate::errors::{ Result , conflict };
use crate::models::files::Download;

/// The largest file read this way. All of it is in memory while it is read.
const MAX_BYTES: u64 = 60_000_000;

/// A stored file's text, a paragraph each.
pub fn blocks( mut file: Download ) -> Result<Vec<String>> {
	if file.file.size > MAX_BYTES {
		return Err( conflict( "that file is too large to read as text" ).into() );
	}
	let mut body = Vec::with_capacity( file.file.size as usize );
	file.reader.read_to_end( &mut body )?;
	if body.starts_with( b"%PDF-" ) || body[ ..body.len().min( 4096 ) ].contains( &0 ) {
		return Err( conflict( "that file is not a text; files_download_url gives its address" ).into() );
	}
	let base = Url::parse( "https://file.invalid/" )?;
	let fetched = fetch::Fetched::new( base , &file.file.media_type , body , false );
	let is_html = kind_of( &fetched ) == Shape::Html;
	let text = decode( &fetched.body , None , is_html );
	let found = if is_html { html::extract( &text , &fetched.url , &html::Rules { links: false , ..html::Rules::default() } ) } else { plain( text ) };
	Ok( found.sections.iter().flat_map( |section| heading( section ).into_iter().chain( section.blocks.iter().cloned() ) ).collect() )
}

pub fn split( blocks: Vec<String> , part_tokens: usize ) -> Vec<String> {
	let pieces = blocks.into_iter().map( |text| parts::Piece { section: 0 , text } ).collect();
	parts::split( pieces , part_tokens ).into_iter().map( |part| part.text ).collect()
}

pub struct Passage {
	/// From 1.
	pub part: usize,
	/// The page of a crawl it is on, or empty.
	pub page: String,
	pub text: String,
}

/// Paragraphs with the words in them: the exact words, or else every word
/// somewhere.
pub fn find( parts: &[ String ] , wanted: &str ) -> Vec<Passage> {
	let wanted = wanted.to_lowercase();
	let words: Vec<&str> = wanted.split_whitespace().collect();
	let phrase = words.join( " " );
	let search = |test: &dyn Fn( &str ) -> bool , mark: &str| {
		let ( mut found , mut page ) = ( Vec::new() , "" );
		for ( at , part ) in parts.iter().enumerate() {
			for text in part.split( "\n\n" ) {
				if let Some( name ) = text.strip_prefix( PAGE_MARK ) {
					page = name;
				}
				if test( &text.to_lowercase() ) {
					found.push( Passage { part: at + 1 , page: page.to_string() , text: around( text , mark ) } );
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

#[cfg( test )]
mod tests {
	use super::*;

	#[test]
	fn words_are_found_with_their_page() {
		let parts = [ format!( "{PAGE_MARK}1: One | https://a.test/\n\nA red fox." ) , format!( "{PAGE_MARK}2: Two | https://a.test/2\n\nThe fox was red." ) ];
		let exact = find( &parts , "Red Fox" );
		assert_eq!( exact.len() , 1 );
		assert_eq!( ( exact[ 0 ].part , exact[ 0 ].page.as_str() ) , ( 1 , "1: One | https://a.test/" ) );
		assert_eq!( find( &parts , "fox red" ).len() , 2 );
		assert!( find( &parts , "cat" ).is_empty() );
	}
}
