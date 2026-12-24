//! Cutting a long text into parts a chat can take, at paragraph ends, and
//! never losing a character of it.

/// A cautious guess at how many tokens a text costs: four plain letters to a
/// token, and one token for each letter outside ASCII.
fn quarter_tokens( text: &str ) -> usize {
	text.chars().map( |letter| if letter.is_ascii() { 1 } else { 4 } ).sum()
}

/// One piece of text, and the section it belongs to.
pub struct Piece {
	pub section: usize,
	pub text: String,
}

pub struct Part {
	/// The section its first piece belongs to.
	pub sections: Vec<usize>,
	pub text: String,
}

/// Joins pieces into parts of at most `tokens` each.
pub fn split( pieces: Vec<Piece> , tokens: usize ) -> Vec<Part> {
	let limit = tokens.max( 1 ) * 4;
	let mut parts: Vec<Part> = Vec::new();
	let mut size = 0;
	for piece in pieces {
		for text in fit( piece.text , limit ) {
			let cost = quarter_tokens( &text ) + 2;
			match parts.last_mut() {
				Some( part ) if size + cost <= limit => {
					part.text.push_str( "\n\n" );
					part.text.push_str( &text );
					part.sections.push( piece.section );
					size += cost;
				}
				_ => {
					parts.push( Part { sections: vec![ piece.section ] , text } );
					size = cost;
				}
			}
		}
	}
	if parts.is_empty() {
		parts.push( Part { sections: vec![ 0 ] , text: String::new() } );
	}
	parts
}

/// A piece too long for one part, cut at line ends, then sentence ends, then
/// spaces, then anywhere.
fn fit( text: String , limit: usize ) -> Vec<String> {
	let limit = limit.saturating_sub( 2 ).max( 4 );
	let mut done = Vec::new();
	let mut rest = text.as_str();
	while quarter_tokens( rest ) > limit {
		let mut cost = 0;
		let mut end = 0;
		for ( at , letter ) in rest.char_indices() {
			cost += if letter.is_ascii() { 1 } else { 4 };
			if cost > limit {
				break;
			}
			end = at + letter.len_utf8();
		}
		let window = &rest[ ..end ];
		let half = window.len() / 2;
		let cut = [ "\n" , ". " , " " ]
			.iter()
			.find_map( |mark| window.rfind( mark ).map( |at| at + mark.len() ).filter( |at| *at > half ) )
			.unwrap_or( end );
		done.push( rest[ ..cut ].trim_end().to_string() );
		rest = &rest[ cut.. ];
	}
	done.push( rest.to_string() );
	done.retain( |piece| !piece.is_empty() );
	done
}

#[cfg( test )]
mod tests {
	use super::*;

	fn letters( text: &str ) -> String {
		text.chars().filter( |letter| !letter.is_whitespace() ).collect()
	}

	#[test]
	fn nothing_is_lost_and_nothing_is_too_long() {
		let texts = [
			"Short. ".repeat( 3 ),
			"A sentence of words. ".repeat( 300 ),
			"x".repeat( 3000 ),
			"\u{72ac}".repeat( 900 ),
			"| a | b |\n".repeat( 400 ),
		];
		for tokens in [ 50 , 101 , 700 ] {
			let pieces = texts.iter().enumerate().map( |( section , text )| Piece { section , text: text.clone() } );
			let parts = split( pieces.collect() , tokens );
			let joined: String = parts.iter().map( |part| letters( &part.text ) ).collect();
			assert_eq!( joined , letters( &texts.concat() ) );
			for part in &parts {
				assert!( quarter_tokens( &part.text ) <= tokens * 4 );
			}
		}
	}

	#[test]
	fn an_empty_page_is_one_empty_part() {
		assert_eq!( split( Vec::new() , 100 ).len() , 1 );
	}
}
