//! A page's HTML as plain text in sections, with nothing cut: whatever is left
//! out is counted, so the caller can say so.

use std::collections::HashSet;

use ego_tree::{ NodeId , NodeRef };
use scraper::{ ElementRef , Html , Node , Selector };
use url::Url;

/// Never page text, whatever a site's rules say.
const NEVER: &str = "script, style, noscript, template, svg, iframe, object, embed, button, select, textarea, input, head";
/// Left out unless a site's rules keep it.
const FURNITURE: &str = "nav, body > footer, [role=navigation], [role=banner], [role=contentinfo], [role=search], [role=dialog], [role=alertdialog], .headerlink";
/// Where a page says its own content is, most complete first, with the least
/// text that makes it believable.
const CONTENT: &[ ( &str , usize ) ] = &[ ( "main" , 500 ) , ( "[role=main]" , 500 ) , ( "article" , 1500 ) ];

const MAX_DEPTH: usize = 150;
const MAX_SPAN: usize = 40;
/// A cell longer than this, in a table with no header cells or with a table inside
/// it, means the table is only there for layout.
const LAYOUT_CELL: usize = 1500;
/// Stands for a <br> until the text is tidied.
const BREAK: char = '\u{E000}';

#[derive( Default )]
pub struct Rules {
	pub content: Vec<Selector>,
	pub keep: Vec<Selector>,
	pub drop: Vec<Selector>,
	pub images: bool,
	pub links: bool,
	/// Read everything, menus and footers too.
	pub whole_page: bool,
}

#[derive( Debug , Clone , Default , PartialEq )]
pub struct Section {
	/// 0 for the text before the first heading.
	pub level: u8,
	pub title: String,
	pub blocks: Vec<String>,
}

#[derive( Debug , Clone , PartialEq , Eq , Hash )]
pub struct Link {
	pub text: String,
	pub url: String,
}

#[derive( Debug , Default )]
pub struct Extracted {
	pub title: String,
	pub description: String,
	pub language: String,
	pub sections: Vec<Section>,
	pub links: Vec<Link>,
	/// Characters outside the part taken as the page's content.
	pub left_out: usize,
	pub needs_javascript: bool,
}

fn select( css: &str ) -> Selector {
	Selector::parse( css ).expect( "a fixed selector parses" )
}

pub fn extract( html: &str , base: &Url , rules: &Rules ) -> Extracted {
	let page = Html::parse_document( html );
	let base = page
		.select( &select( "base[href]" ) )
		.next()
		.and_then( |found| base.join( found.attr( "href" )? ).ok() )
		.unwrap_or_else( || base.clone() );
	let mut dropped: HashSet<NodeId> = HashSet::new();
	if !rules.whole_page {
		dropped.extend( page.select( &select( FURNITURE ) ).map( |found| found.id() ) );
		for selector in &rules.drop {
			dropped.extend( page.select( selector ).map( |found| found.id() ) );
		}
		for selector in &rules.keep {
			for found in page.select( selector ) {
				dropped.remove( &found.id() );
			}
		}
	}
	dropped.extend( page.select( &select( NEVER ) ).map( |found| found.id() ) );

	let body = page.select( &select( "body" ) ).next().unwrap_or_else( || page.root_element() );
	let everything = visible_length( body , &HashSet::from_iter( page.select( &select( NEVER ) ).map( |found| found.id() ) ) );
	let roots = roots( &page , body , rules , &dropped );
	let mut walker = Walker {
		base: &base,
		dropped: &dropped,
		rules,
		sections: vec![ Section::default() ],
		inline: String::new(),
		links: Vec::new(),
		seen: HashSet::new(),
	};
	for root in &roots {
		walker.children( *root , 0 );
		walker.flush();
	}
	let taken: usize = roots.iter().map( |root| visible_length( *root , &dropped ) ).sum();
	let mut sections = walker.sections;
	let links = walker.links;
	if sections.len() > 1 && sections[ 0 ].blocks.is_empty() {
		sections.remove( 0 );
	}
	let meta = |css: &str| {
		page.select( &select( css ) )
			.find_map( |found| found.attr( "content" ).map( tidy ).filter( |text| !text.is_empty() ) )
			.unwrap_or_default()
	};
	let mut title = meta( "meta[property='og:title']" );
	if title.is_empty() {
		title = page.select( &select( "title, h1" ) ).next().map( |found| tidy( &found.text().collect::<String>() ) ).unwrap_or_default();
	}
	let mut description = meta( "meta[property='og:description']" );
	if description.is_empty() {
		description = meta( "meta[name=description]" );
	}
	let scripts = page.select( &select( "script" ) ).count();
	Extracted {
		title,
		description,
		language: page.root_element().attr( "lang" ).unwrap_or_default().to_string(),
		needs_javascript: taken < 400 && scripts > 0 && html.len() > taken * 10,
		sections,
		links,
		left_out: everything.saturating_sub( taken ),
	}
}

/// The elements that hold the page's content: the site's own rules first, then
/// what the page marks as its content, then the whole body.
fn roots<'a>( page: &'a Html , body: ElementRef<'a> , rules: &Rules , dropped: &HashSet<NodeId> ) -> Vec<ElementRef<'a>> {
	if rules.whole_page {
		return vec![ body ];
	}
	let mut chosen: Vec<ElementRef> = Vec::new();
	let wanted: HashSet<NodeId> =
		rules.content.iter().flat_map( |selector| page.select( selector ) ).map( |found| found.id() ).collect();
	if !wanted.is_empty() {
		// In page order, and never one inside another.
		for found in body.descendent_elements() {
			let is_inside = found.ancestors().any( |above| wanted.contains( &above.id() ) );
			if wanted.contains( &found.id() ) && !is_inside {
				chosen.push( found );
			}
		}
		if chosen.iter().any( |found| visible_length( *found , dropped ) > 0 ) {
			return chosen;
		}
	}
	for ( css , least ) in CONTENT {
		let selector = select( css );
		let mut found = page.select( &selector );
		if let ( Some( only ) , None ) = ( found.next() , found.next() )
			&& visible_length( only , dropped ) >= *least
		{
			return vec![ only ];
		}
	}
	vec![ body ]
}

/// Characters of text a reader would see, spaces not counted.
fn visible_length( root: ElementRef , dropped: &HashSet<NodeId> ) -> usize {
	let mut total = 0;
	let mut waiting: Vec<NodeRef<Node>> = vec![ *root ];
	while let Some( node ) = waiting.pop() {
		match node.value() {
			Node::Text( text ) => total += text.chars().filter( |letter| !letter.is_whitespace() ).count(),
			Node::Element( _ ) => {
				let is_out = dropped.contains( &node.id() ) || ElementRef::wrap( node ).is_some_and( is_hidden );
				if !is_out {
					waiting.extend( node.children() );
				}
			}
			_ => {}
		}
	}
	total
}

fn is_hidden( element: ElementRef ) -> bool {
	if element.attr( "hidden" ).is_some_and( |value| value != "until-found" ) || element.attr( "aria-hidden" ) == Some( "true" ) {
		return true;
	}
	element.attr( "style" ).is_some_and( |style| {
		let style: String = style.chars().filter( |letter| !letter.is_whitespace() ).collect::<String>().to_ascii_lowercase();
		style.contains( "display:none" ) || style.contains( "visibility:hidden" )
	} )
}

/// One line of text: spaces run together, <br> kept as a line end.
fn tidy( text: &str ) -> String {
	let lines = text.split( BREAK ).map( |line| line.split_whitespace().collect::<Vec<_>>().join( " " ) );
	lines.collect::<Vec<_>>().join( "\n" ).trim().to_string()
}

fn heading_level( name: &str ) -> Option<u8> {
	match name.as_bytes() {
		[ b'h' , digit @ b'1'..=b'6' ] => Some( digit - b'0' ),
		_ => None,
	}
}

fn has_heading( element: ElementRef ) -> bool {
	element.descendent_elements().any( |found| heading_level( found.value().name() ).is_some() )
}

fn is_block( name: &str ) -> bool {
	matches!(
		name,
		"address" | "article" | "aside" | "center" | "dd" | "details" | "dialog" | "div" | "dl" | "dt"
			| "fieldset" | "figure" | "footer" | "form" | "header" | "hgroup" | "hr" | "legend" | "main"
			| "menu" | "nav" | "p" | "section" | "summary" | "li" | "tr" | "tbody" | "thead" | "td" | "th"
			| "option" | "body" | "html" | "noscript" | "caption"
	)
}

/// The formula as its author wrote it.
fn formula( element: ElementRef ) -> String {
	if let Some( text ) = element.attr( "alttext" ) {
		return text.to_string();
	}
	let tex = select( "annotation[encoding='application/x-tex']" );
	match element.select( &tex ).next() {
		Some( found ) => found.text().collect(),
		None => element.text().collect(),
	}
}

struct Walker<'a> {
	base: &'a Url,
	dropped: &'a HashSet<NodeId>,
	rules: &'a Rules,
	sections: Vec<Section>,
	inline: String,
	links: Vec<Link>,
	seen: HashSet<Link>,
}

impl Walker<'_> {
	fn push( &mut self , block: String ) {
		if !block.is_empty()
			&& let Some( section ) = self.sections.last_mut()
		{
			section.blocks.push( block );
		}
	}

	/// Ends the paragraph being gathered.
	fn flush( &mut self ) {
		let text = tidy( &std::mem::take( &mut self.inline ) );
		self.push( text );
	}

	fn children( &mut self , element: ElementRef , depth: usize ) {
		if depth > MAX_DEPTH {
			// Too deep to be a person's page. The text is still all there.
			self.inline.push( ' ' );
			self.inline.extend( element.text() );
			return;
		}
		for child in element.children() {
			if let Node::Text( text ) = child.value() {
				self.inline.push_str( text );
			} else if let Some( child ) = ElementRef::wrap( child ) {
				self.element( child , depth + 1 );
			}
		}
	}

	fn element( &mut self , element: ElementRef , depth: usize ) {
		if self.dropped.contains( &element.id() ) {
			return;
		}
		let name = element.value().name();
		if name == "math" {
			self.inline.push_str( &formula( element ) );
			return;
		}
		if is_hidden( element ) {
			// Sites hide the readable copy of a formula beside its picture.
			if let Some( math ) = element.select( &select( "math" ) ).next() {
				self.inline.push_str( &formula( math ) );
			}
			return;
		}
		if let Some( level ) = heading_level( name ) {
			self.flush();
			let title = self.capture( element , depth ).join( " " ).replace( '\n' , " " );
			let title = title.trim_end_matches( [ '\u{b6}' , ' ' ] ).to_string();
			if !title.is_empty() {
				self.sections.push( Section { level , title , blocks: Vec::new() } );
			}
			return;
		}
		match name {
			"br" => self.inline.push( BREAK ),
			"img" => {
				if self.rules.images
					&& let Some( alt ) = element.attr( "alt" ).map( tidy ).filter( |alt| !alt.is_empty() )
				{
					self.inline.push_str( &format!( " [Image: {alt}] " ) );
				} else {
					self.inline.push( ' ' );
				}
			}
			"a" => self.link( element , depth ),
			"pre" => {
				self.flush();
				let text: String = element.text().collect();
				if !text.trim().is_empty() {
					self.push( format!( "```\n{}\n```" , text.trim_matches( '\n' ).trim_end() ) );
				}
			}
			"blockquote" => {
				self.flush();
				let quoted = self.capture( element , depth ).join( "\n" );
				self.push( quoted.lines().map( |line| format!( "> {line}" ) ).collect::<Vec<_>>().join( "\n" ) );
			}
			"figcaption" => {
				self.flush();
				let caption = self.capture( element , depth ).join( " " );
				if self.rules.images && !caption.is_empty() {
					self.push( format!( "[Caption: {caption}]" ) );
				}
			}
			"ul" | "ol" if !has_heading( element ) => self.list( element , depth ),
			"table" if !has_heading( element ) => self.table( element , depth ),
			_ if is_block( name ) || matches!( name , "ul" | "ol" | "table" ) => {
				self.flush();
				self.children( element , depth );
				self.flush();
			}
			_ => self.children( element , depth ),
		}
	}

	/// The blocks inside an element, kept apart from the page's own.
	fn capture( &mut self , element: ElementRef , depth: usize ) -> Vec<String> {
		let sections = std::mem::replace( &mut self.sections , vec![ Section::default() ] );
		let inline = std::mem::take( &mut self.inline );
		self.children( element , depth );
		self.flush();
		self.inline = inline;
		let inside = std::mem::replace( &mut self.sections , sections );
		let mut blocks = Vec::new();
		for section in inside {
			if !section.title.is_empty() {
				blocks.push( section.title );
			}
			blocks.extend( section.blocks );
		}
		blocks
	}

	fn link( &mut self , element: ElementRef , depth: usize ) {
		// Links side by side are kept apart by styling, which text does not have.
		let before = element.prev_sibling().and_then( ElementRef::wrap );
		if before.is_some_and( |before| before.value().name() == "a" ) {
			self.inline.push( ' ' );
		}
		let start = self.inline.len();
		let before = self.block_count();
		self.children( element , depth );
		let target = element.attr( "href" ).filter( |href| !href.starts_with( '#' ) ).and_then( |href| self.base.join( href ).ok() );
		let Some( target ) = target.filter( |url| matches!( url.scheme() , "http" | "https" ) ) else { return };
		// A block inside the link has already ended the paragraph it began.
		let is_inline = before == self.block_count() && start <= self.inline.len();
		let mut text = if is_inline { tidy( &self.inline[ start.. ] ) } else { String::new() };
		if text.is_empty() {
			text = tidy( &element.text().collect::<Vec<_>>().join( " " ) );
		}
		if text.is_empty() {
			text = element.attr( "aria-label" ).or( element.attr( "title" ) ).map( tidy ).unwrap_or_default();
		}
		if text.is_empty() {
			return;
		}
		if self.rules.links && is_inline {
			self.inline.push_str( &format!( " ({target})" ) );
		}
		let link = Link { text: text.replace( '\n' , " " ) , url: target.to_string() };
		if self.seen.insert( link.clone() ) {
			self.links.push( link );
		}
	}

	fn block_count( &self ) -> usize {
		self.sections.iter().map( |section| section.blocks.len() + 1 ).sum()
	}

	fn list( &mut self , element: ElementRef , depth: usize ) {
		self.flush();
		let is_numbered = element.value().name() == "ol";
		let mut number = element.attr( "start" ).and_then( |start| start.parse::<i64>().ok() ).unwrap_or( 1 );
		let mut lines = Vec::new();
		for child in element.children() {
			let blocks = match ElementRef::wrap( child ) {
				Some( item ) if !self.dropped.contains( &item.id() ) && !is_hidden( item ) => self.capture( item , depth + 1 ),
				Some( _ ) => continue,
				None => child.value().as_text().map( |text| tidy( text ) ).filter( |text| !text.is_empty() ).into_iter().collect(),
			};
			let text = blocks.join( "\n" );
			if text.is_empty() {
				continue;
			}
			let mark = if is_numbered { format!( "{number}. " ) } else { "- ".to_string() };
			number += 1;
			lines.push( format!( "{mark}{}" , text.replace( '\n' , "\n  " ) ) );
		}
		self.push( lines.join( "\n" ) );
	}

	fn table( &mut self , table: ElementRef , depth: usize ) {
		self.flush();
		let is_own = |found: &ElementRef| {
			let above = found.ancestors().filter_map( ElementRef::wrap ).find( |above| above.value().name() == "table" );
			above.is_some_and( |above| above.id() == table.id() )
		};
		let mut lines = Vec::new();
		let mut carried: Vec<( usize , String )> = Vec::new();
		let mut has_header = false;
		let mut is_layout = table.attr( "role" ) == Some( "presentation" );
		let has_names = table.select( &select( "th" ) ).any( |cell| is_own( &cell ) );
		for row in table.select( &select( "tr" ) ).filter( is_own ) {
			if is_layout {
				break;
			}
			if self.dropped.contains( &row.id() ) || is_hidden( row ) {
				continue;
			}
			let mut cells: Vec<String> = Vec::new();
			let mut headers = 0;
			let mut own = 0;
			let fill = |cells: &mut Vec<String> , carried: &mut Vec<( usize , String )>| {
				while let Some( ( left , text ) ) = carried.get_mut( cells.len() ).filter( |( left , _ )| *left > 0 ) {
					*left -= 1;
					cells.push( text.clone() );
				}
			};
			for cell in row.child_elements().filter( |cell| matches!( cell.value().name() , "td" | "th" ) ) {
				fill( &mut cells , &mut carried );
				let is_out = self.dropped.contains( &cell.id() ) || is_hidden( cell );
				let text = if is_out { String::new() } else { self.capture( cell , depth + 1 ).join( "; " ).replace( '\n' , "; " ) };
				let is_long = text.chars().count() > LAYOUT_CELL;
				is_layout |= is_long && ( !has_names || cell.select( &select( "table" ) ).next().is_some() );
				let span = |name: &str| cell.attr( name ).and_then( |value| value.parse::<usize>().ok() ).unwrap_or( 1 ).clamp( 1 , MAX_SPAN );
				own += 1;
				headers += usize::from( cell.value().name() == "th" );
				let below = span( "rowspan" ) - 1;
				for column in 0..span( "colspan" ) {
					let at = cells.len();
					if carried.len() <= at {
						carried.resize( at + 1 , ( 0 , String::new() ) );
					}
					let shown = if column == 0 { text.clone() } else { String::new() };
					carried[ at ] = ( below , shown.clone() );
					cells.push( shown );
				}
			}
			fill( &mut cells , &mut carried );
			if cells.iter().all( String::is_empty ) {
				continue;
			}
			if own == 1 && cells.iter().filter( |cell| !cell.is_empty() ).count() == 1 {
				lines.push( cells.concat() );
			} else if cells.len() == 2 && headers == 1 && !cells[ 0 ].is_empty() {
				lines.push( format!( "{}: {}" , cells[ 0 ] , cells[ 1 ] ) );
			} else {
				let count = cells.len();
				lines.push( format!( "| {} |" , cells.join( " | " ) ) );
				if !has_header && headers == own && own > 1 {
					has_header = true;
					lines.push( format!( "|{}" , " --- |".repeat( count ) ) );
				}
			}
		}
		if is_layout {
			self.children( table , depth );
			self.flush();
			return;
		}
		let caption = table.select( &select( "caption" ) ).find( is_own ).map( |found| self.capture( found , depth + 1 ).join( " " ) );
		if let Some( caption ) = caption.filter( |caption| !caption.is_empty() ) {
			lines.insert( 0 , format!( "Table: {caption}" ) );
		}
		self.push( lines.join( "\n" ) );
	}
}

#[cfg( test )]
mod tests {
	use super::*;

	fn read( html: &str , rules: &Rules ) -> Extracted {
		extract( html , &Url::parse( "https://example.com/a/b" ).unwrap() , rules )
	}

	fn text( html: &str ) -> String {
		let found = read( html , &Rules { images: true , ..Rules::default() } );
		let sections = found.sections.iter().map( |section| {
			let mut all = vec![ format!( "#{} {}" , section.level , section.title ) ];
			all.extend( section.blocks.clone() );
			all.join( "\n" )
		} );
		sections.collect::<Vec<_>>().join( "\n" )
	}

	#[test]
	fn headings_make_sections() {
		let found = text( "<p>Start <b>here</b>.<p>Two<br>lines<h2>One <i>x</i></h2><div>a<p>b</div><h3>Sub</h3>c" );
		assert_eq!( found , "#0 \nStart here.\nTwo\nlines\n#2 One x\na\nb\n#3 Sub\nc" );
	}

	#[test]
	fn lists_nest() {
		let found = text( "<ul><li>a<ul><li>b<li>c</ul><li>d</ul><ol start=3><li>e<li>f</ol>" );
		assert_eq!( found , "#0 \n- a\n  - b\n  - c\n- d\n3. e\n4. f" );
	}

	#[test]
	fn a_table_keeps_its_columns() {
		let html = "<table><caption>Wins</caption><tr><th>Year<th>Team<th>N<tr><td rowspan=2>1990<td>A<td>1<tr><td>B<td>2</table>";
		assert_eq!( text( html ) , "#0 \nTable: Wins\n| Year | Team | N |\n| --- | --- | --- |\n| 1990 | A | 1 |\n| 1990 | B | 2 |" );
	}

	#[test]
	fn a_fact_box_reads_as_pairs() {
		let html = "<table><tr><th colspan=2>Dog<tr><th>Kingdom<td>Animalia</table>";
		assert_eq!( text( html ) , "#0 \nDog\nKingdom: Animalia" );
	}

	#[test]
	fn a_long_cell_does_not_spoil_a_fact_box() {
		let names = "<li>name".repeat( 500 );
		let facts = format!( "<table><tr><th>Kind<td>Dog<tr><th>Names<td><ul>{names}</ul></table>" );
		assert!( text( &facts ).starts_with( "#0 \nKind: Dog\nNames: - name; - name" ) );
		let layout = format!( "<table><tr><td><p>One<p>{}</table>" , "word ".repeat( 400 ) );
		assert!( text( &layout ).starts_with( "#0 \nOne\nword" ) );
	}

	#[test]
	fn links_side_by_side_stay_apart() {
		assert_eq!( text( "<h2>Tags<a class=headerlink href=#t>\u{b6}</a></h2><a href=/a>one</a><a href=/b>two</a>" ) , "#2 Tags\none two" );
	}

	#[test]
	fn hidden_text_and_scripts_are_not_read() {
		let html = "<p>a<span style='display: none'>b</span><script>c</script><p aria-hidden=true>d<p hidden>e<p>f";
		assert_eq!( text( html ) , "#0 \na\nf" );
	}

	#[test]
	fn a_formula_is_its_source() {
		let html = "<p>x <span style='display:none'><math alttext='E=mc^2'><mi>E</mi></math></span><img aria-hidden=true alt=no> y";
		assert_eq!( text( html ) , "#0 \nx E=mc^2 y" );
	}

	#[test]
	fn what_is_left_out_is_counted() {
		let long = "word ".repeat( 200 );
		let html = format!( "<nav>menu</nav><main><h1>T</h1><p>{long}</main><div>beside</div>" );
		let found = read( &html , &Rules::default() );
		assert_eq!( found.left_out , 10 );
		assert_eq!( found.sections.len() , 1 );
		let whole = read( &html , &Rules { whole_page: true , ..Rules::default() } );
		assert_eq!( whole.left_out , 0 );
	}

	#[test]
	fn a_sites_own_rules_win() {
		let rules = Rules {
			content: vec![ select( ".post" ) ],
			keep: vec![ select( "nav.toc" ) ],
			drop: vec![ select( ".ad" ) ],
			..Rules::default()
		};
		let html = "<div>no</div><div class=post>one<div class=ad>ad</div><nav class=toc>toc</nav></div><div class=post>two</div>";
		assert_eq!( read( html , &rules ).sections[ 0 ].blocks , [ "one" , "toc" , "two" ] );
	}

	#[test]
	fn links_are_whole_addresses() {
		let found = read( "<p>See <a href='../c'>this <b>page</b></a> <a href='#x'>up</a> <a href='javascript:x'>js</a>" , &Rules { links: true , ..Rules::default() } );
		assert_eq!( found.links , [ Link { text: "this page".into() , url: "https://example.com/c".into() } ] );
		assert_eq!( found.sections[ 0 ].blocks , [ "See this page (https://example.com/c) up js" ] );
	}

	#[test]
	fn a_page_nested_too_deep_is_still_read() {
		let html = format!( "{}deep{}" , "<div>".repeat( 5000 ) , "</div>".repeat( 5000 ) );
		assert!( text( &html ).contains( "deep" ) );
	}

	#[test]
	fn an_empty_shell_needs_javascript() {
		let html = format!( "<div id=root></div><script>{}</script>" , "x".repeat( 5000 ) );
		assert!( read( &html , &Rules::default() ).needs_javascript );
	}
}
