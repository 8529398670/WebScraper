//! What a site gives out on purpose: feeds, sitemaps, and the article text
//! many pages carry as data beside their HTML. Always better than scraping.

use scraper::{ Html , Selector };
use serde_json::Value;
use url::Url;

use super::html::{ Extracted , Link , Section };
use super::{ decode , fetch };
use crate::config::Config;
use crate::errors::{ Result , conflict };

const MAX_SITEMAPS: usize = 12;
const MAX_PAGES: usize = 20_000;

/// A feed as a page: a section for each entry.
pub fn feed( body: &[ u8 ] , url: &Url ) -> Option<Extracted> {
	let feed = feed_rs::parser::Builder::new().base_uri( Some( url.as_str() ) ).build().parse( body ).ok()?;
	let words = |html: &str| Html::parse_fragment( html ).root_element().text().collect::<Vec<_>>().join( " " ).split_whitespace().collect::<Vec<_>>().join( " " );
	let mut page = Extracted {
		title: feed.title.map( |title| words( &title.content ) ).unwrap_or_default(),
		description: feed.description.map( |text| words( &text.content ) ).unwrap_or_default(),
		language: feed.language.unwrap_or_default(),
		..Extracted::default()
	};
	for entry in feed.entries {
		let title = entry.title.map( |title| words( &title.content ) ).filter( |title| !title.is_empty() ).unwrap_or_else( || "(no title)".into() );
		let mut blocks = Vec::new();
		blocks.extend( entry.published.or( entry.updated ).map( |at| at.to_string() ) );
		let body = entry.content.and_then( |content| content.body ).or( entry.summary.map( |summary| summary.content ) );
		blocks.extend( body.map( |body| words( &body ) ).filter( |body| !body.is_empty() ) );
		if let Some( link ) = entry.links.first() {
			blocks.push( link.href.clone() );
			page.links.push( Link { text: title.clone() , url: link.href.clone() } );
		}
		page.sections.push( Section { level: 2 , title , blocks } );
	}
	( !page.sections.is_empty() ).then_some( page )
}

/// The longest `articleBody` in a page's JSON-LD.
pub fn article( html: &str ) -> Option<Extracted> {
	fn longest<'a>( value: &'a Value , best: &mut Option<&'a serde_json::Map<String , Value>> ) {
		match value {
			Value::Array( list ) => list.iter().for_each( |one| longest( one , best ) ),
			Value::Object( map ) => {
				let length = |map: &serde_json::Map<String , Value>| map.get( "articleBody" ).and_then( Value::as_str ).map_or( 0 , str::len );
				if length( map ) > best.map_or( 0 , length ) {
					*best = Some( map );
				}
				map.values().for_each( |one| longest( one , best ) );
			}
			_ => {}
		}
	}
	let page = Html::parse_document( html );
	let scripts = Selector::parse( "script[type='application/ld+json']" ).expect( "a fixed selector parses" );
	let data: Vec<Value> = page.select( &scripts ).filter_map( |one| serde_json::from_str( &one.text().collect::<String>() ).ok() ).collect();
	let mut best = None;
	data.iter().for_each( |one| longest( one , &mut best ) );
	let best = best?;
	let text = |name: &str| best.get( name ).and_then( Value::as_str ).unwrap_or_default().to_string();
	let blocks: Vec<String> = text( "articleBody" ).lines().map( str::trim ).filter( |line| !line.is_empty() ).map( str::to_string ).collect();
	Some( Extracted {
		title: text( "headline" ),
		description: text( "description" ),
		sections: vec![ Section { blocks , ..Section::default() } ],
		..Extracted::default()
	} )
}

pub struct Pages {
	pub urls: Vec<String>,
	/// The site's own lists that were read.
	pub from: Vec<String>,
	pub is_cut: bool,
}

/// Every page a site lists in its sitemaps. Those are named in robots.txt, or
/// are at the usual address.
pub fn site_pages( config: &Config , site: &Url ) -> Result<Pages> {
	let text = |url: &Url| fetch::fetch( config , url ).ok().filter( |found| !found.is_cut ).map( |found| decode( &found.body , None , false ) );
	let mut waiting: Vec<Url> = Vec::new();
	if let Some( robots ) = text( &site.join( "/robots.txt" )? ) {
		let named = robots.lines().filter_map( |line| {
			let ( name , value ) = line.split_once( ':' )?;
			name.trim().eq_ignore_ascii_case( "sitemap" ).then( || fetch::parse_url( value ).ok() ).flatten()
		} );
		waiting.extend( named );
	}
	if waiting.is_empty() {
		waiting.push( site.join( "/sitemap.xml" )? );
	}
	waiting.reverse();
	let ( mut urls , mut from , mut count ) = ( Vec::new() , Vec::new() , 0 );
	while let Some( next ) = waiting.pop() {
		if count == MAX_SITEMAPS || urls.len() >= MAX_PAGES {
			waiting.push( next );
			break;
		}
		count += 1;
		let Some( list ) = text( &next ) else { continue };
		let found = locations( &list );
		if found.is_empty() {
			continue;
		}
		from.push( next.to_string() );
		if list.contains( "<sitemapindex" ) {
			waiting.extend( found.iter().rev().filter_map( |url| fetch::parse_url( url ).ok() ) );
		} else {
			urls.extend( found );
		}
	}
	if from.is_empty() {
		return Err( conflict( format!( "{} has no list of its pages that could be read; use get_links on its front page" , site.host_str().unwrap_or_default() ) ).into() );
	}
	let is_cut = !waiting.is_empty() || urls.len() > MAX_PAGES;
	urls.truncate( MAX_PAGES );
	Ok( Pages { urls , from , is_cut } )
}

/// The addresses in a sitemap. Only `<loc>` matters, so no XML parser is needed.
fn locations( xml: &str ) -> Vec<String> {
	let pieces = xml.split( "<loc>" ).skip( 1 ).filter_map( |rest| rest.split_once( "</loc>" ) );
	pieces
		.map( |( url , _ )| url.trim().trim_start_matches( "<![CDATA[" ).trim_end_matches( "]]>" ).trim().replace( "&amp;" , "&" ) )
		.filter( |url| url.starts_with( "http" ) )
		.collect()
}

#[cfg( test )]
mod tests {
	use super::*;

	#[test]
	fn a_feed_has_a_section_for_each_entry() {
		let xml = b"<rss version=\"2.0\"><channel><title>News</title><item><title>One</title><link>https://example.com/1</link><description>&lt;p&gt;First &lt;b&gt;words&lt;/b&gt;&lt;/p&gt;</description></item></channel></rss>";
		let page = feed( xml , &Url::parse( "https://example.com/feed" ).unwrap() ).unwrap();
		assert_eq!( ( page.title.as_str() , page.sections.len() ) , ( "News" , 1 ) );
		assert_eq!( page.sections[ 0 ].blocks , [ "First words" , "https://example.com/1" ] );
		assert!( feed( b"<note>hello</note>" , &Url::parse( "https://example.com" ).unwrap() ).is_none() );
	}

	#[test]
	fn an_article_is_found_in_its_data() {
		let html = r#"<script type="application/ld+json">{"@graph":[{"headline":"A","articleBody":"One.\n\nTwo."},{"articleBody":"x"}]}</script>"#;
		let page = article( html ).unwrap();
		assert_eq!( page.sections[ 0 ].blocks , [ "One." , "Two." ] );
		assert!( article( "<p>nothing" ).is_none() );
	}

	#[test]
	fn a_sitemap_lists_addresses() {
		let found = locations( "<url><loc> https://a.com/?x=1&amp;y=2 </loc></url><url><loc><![CDATA[https://a.com/b]]></loc></url>" );
		assert_eq!( found , [ "https://a.com/?x=1&y=2" , "https://a.com/b" ] );
	}
}
