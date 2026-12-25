//! The value rules of CFG-11. Every problem is collected, and each message
//! begins with the key it is about (CFG-10).

use std::net::{ IpAddr , Ipv4Addr , Ipv6Addr };

use super::Config;
use crate::brand;

/// Every way `config` breaks a rule, or none.
pub fn problems( config: &Config ) -> Vec<String> {
	let mut found = Vec::new();
	let mut bad = |path: &str , rule: &str| found.push( format!( "{path} {rule}" ) );

	// app
	if config.app.name.trim().is_empty() {
		bad( "app.name" , "must not be empty" );
	}
	if !valid_repo( &config.app.repo ) {
		bad(
			"app.repo",
			"must be empty or an https:// URL with a host, with no query, fragment, user info, space, quote, < or >",
		);
	}
	if config.app.description.chars().count() > 500 {
		bad( "app.description" , "must be at most 500 characters" );
	}
	if !brand::valid_accent( &config.app.accent ) {
		bad( "app.accent" , "must be empty or a color like #1a2b3c" );
	}
	if !brand::valid_initials( &config.app.initials ) {
		bad( "app.initials" , "must be empty or one to three of A-Z and 0-9" );
	}
	if !brand::valid_look( &config.app.look ) {
		bad( "app.look" , "must be style1 or style2" );
	}

	// server
	let server = &config.server;
	if server.host.trim().is_empty() {
		bad( "server.host" , "must not be empty" );
	}
	if server.cookie_name.trim().is_empty() {
		bad( "server.cookie_name" , "must not be empty" );
	}
	if server.proxy_header.trim().is_empty() {
		bad( "server.proxy_header" , "must not be empty" );
	}
	if !( 1..=65535 ).contains( &server.port ) {
		bad( "server.port" , "must be 1 to 65535" );
	}
	if !valid_public_url( &server.public_url ) {
		bad(
			"server.public_url",
			"must be empty or just an origin like https://app.example.com (http or https, a host, an optional port, no path)",
		);
	}
	if server.trust_proxy && server.trusted_proxies.is_empty() {
		bad(
			"server.trusted_proxies",
			"must list at least one address while server.trust_proxy is true",
		);
	}
	for proxy in &server.trusted_proxies {
		if let Err( why ) = check_proxy( proxy ) {
			bad( "server.trusted_proxies" , &why );
		}
	}
	for ( path , value ) in [
		( "server.body_limit_bytes" , server.body_limit_bytes ),
		( "server.rate_limit_max" , server.rate_limit_max ),
		( "server.rate_limit_window_seconds" , server.rate_limit_window_seconds ),
		( "server.rate_limit_signin_max" , server.rate_limit_signin_max ),
		( "server.rate_limit_upload_max" , server.rate_limit_upload_max ),
	] {
		if value <= 0 {
			bad( path , "must be positive" );
		}
	}
	if !matches!( server.maintenance.as_str() , "none" | "read_only" | "full" ) {
		bad( "server.maintenance" , "must be none, read_only or full" );
	}
	if !matches!( server.live_reload.as_str() , "auto" | "always" | "never" ) {
		bad( "server.live_reload" , "must be auto, always or never" );
	}
	if server.announcement.chars().count() > 500 {
		bad( "server.announcement" , "must be at most 500 characters" );
	}
	if config.files.enabled && server.body_limit_bytes < 786_432 {
		bad(
			"server.body_limit_bytes",
			"must be at least 786432 (768 KiB, one upload piece) while files.enabled is true",
		);
	}

	// auth
	let auth = &config.auth;
	for ( path , value ) in [
		( "auth.session_ttl_seconds" , auth.session_ttl_seconds ),
		( "auth.login_token_ttl_seconds" , auth.login_token_ttl_seconds ),
		( "auth.multi_use_login_token_ttl_seconds" , auth.multi_use_login_token_ttl_seconds ),
		( "auth.api_key_ttl_seconds" , auth.api_key_ttl_seconds ),
	] {
		if value <= 0 {
			bad( path , "must be positive" );
		}
	}
	if auth.session_max_age_seconds < auth.session_ttl_seconds {
		bad( "auth.session_max_age_seconds" , "must be at least auth.session_ttl_seconds" );
	}

	let logs = &config.logs;
	if !( 1..=3650 ).contains( &logs.retention_days ) {
		bad( "logs.retention_days" , "must be 1 to 3650" );
	}
	if logs.max_total_mb < 1 {
		bad( "logs.max_total_mb" , "must be at least 1" );
	}
	if logs.max_file_mb < 1 || logs.max_file_mb > logs.max_total_mb {
		bad( "logs.max_file_mb" , "must be at least 1 and at most logs.max_total_mb" );
	}
	if logs.compress_after_days < 0 {
		bad( "logs.compress_after_days" , "must be 0 (never) or more" );
	}

	// reader
	let is_header = |text: &str| text.chars().all( |letter| ( ' '..='~' ).contains( &letter ) );
	if config.reader.user_agent.trim().is_empty() || !is_header( &config.reader.user_agent ) {
		bad( "reader.user_agent" , "must be plain letters, and not empty" );
	}
	if !is_header( &config.reader.contact ) {
		bad( "reader.contact" , "must be plain letters" );
	}
	if !is_header( &config.reader.accept_language ) {
		bad( "reader.accept_language" , "must be plain letters" );
	}
	if !( 1..=60 ).contains( &config.reader.timeout_seconds ) {
		bad( "reader.timeout_seconds" , "must be 1 to 60" );
	}
	if !( 100_000..=50_000_000 ).contains( &config.reader.max_page_bytes ) {
		bad( "reader.max_page_bytes" , "must be 100000 to 50000000" );
	}
	if !( 1..=600 ).contains( &config.reader.requests_per_minute ) {
		bad( "reader.requests_per_minute" , "must be 1 to 600" );
	}
	if !( 500..=20_000 ).contains( &config.reader.part_tokens ) {
		bad( "reader.part_tokens" , "must be 500 to 20000" );
	}
	if !( 0..=10_080 ).contains( &config.reader.cache_minutes ) {
		bad( "reader.cache_minutes" , "must be 0 to 10080" );
	}

	for ( path , address ) in [
		( "reader.worker_url" , &config.reader.worker_url ),
		( "reader.search_url" , &config.reader.search_url ),
		( "drivers.base_url" , &config.drivers.base_url ),
	] {
		let address = address.trim();
		if !address.is_empty() && !address.starts_with( "http://" ) && !address.starts_with( "https://" ) {
			bad( path , "must be empty or start with http:// or https://" );
		}
	}
	if ![ "anthropic" , "openai" ].contains( &config.drivers.provider.as_str() ) {
		bad( "drivers.provider" , "must be anthropic or openai" );
	}
	if config.drivers.model.trim().is_empty() {
		bad( "drivers.model" , "must name a model" );
	}
	if !( 1..=100 ).contains( &config.drivers.max_steps ) {
		bad( "drivers.max_steps" , "must be 1 to 100" );
	}
	if !( 1..=10_000 ).contains( &config.drivers.requests_per_hour ) {
		bad( "drivers.requests_per_hour" , "must be 1 to 10000" );
	}

	if !( 1..=60 ).contains( &config.webhooks.timeout_seconds ) {
		bad( "webhooks.timeout_seconds" , "must be 1 to 60" );
	}

	for ( path , value ) in [
		( "files.max_file_bytes" , config.files.max_file_bytes ),
		( "files.quota_bytes_per_user" , config.files.quota_bytes_per_user ),
		( "files.abandoned_upload_hours" , config.files.abandoned_upload_hours ),
	] {
		if value <= 0 {
			bad( path , "must be positive" );
		}
	}

	if config.transfer.max_bytes <= 0 {
		bad( "transfer.max_bytes" , "must be positive" );
	}

	if config.backups.interval_hours < 1 {
		bad( "backups.interval_hours" , "must be at least 1" );
	}
	if config.backups.keep < 1 {
		bad( "backups.keep" , "must be at least 1" );
	}

	// instances (INST)
	let instances = &config.instances;
	if instances.purge_after_days < 1 {
		bad( "instances.purge_after_days" , "must be at least 1" );
	}
	if instances.max_open < 1 {
		bad( "instances.max_open" , "must be at least 1" );
	}
	for ( path , value ) in [
		( "instances.default_max_accounts" , instances.default_max_accounts ),
		( "instances.default_storage_bytes" , instances.default_storage_bytes ),
		( "instances.default_requests_per_minute" , instances.default_requests_per_minute ),
	] {
		if value < 0 {
			bad( path , "must be 0 (no limit) or more" );
		}
	}

	// docker: these reach shell commands, so each is held to a pattern.
	let docker = &config.docker;
	if !valid_image( &docker.image ) {
		bad(
			"docker.image",
			"must be a lowercase image name such as myapp or registry:5000/team/myapp",
		);
	}
	if !valid_container( &docker.container ) {
		bad(
			"docker.container",
			"must start with a letter or digit and hold only letters, digits, _ . and -",
		);
	}
	if docker.bind_address.parse::<IpAddr>().is_err() {
		bad( "docker.bind_address" , "must be an IP address" );
	}
	if !( 1..=65535 ).contains( &docker.host_port ) {
		bad( "docker.host_port" , "must be 1 to 65535" );
	}
	for ( path , value ) in
		[ ( "docker.data_dir" , &docker.data_dir ) , ( "build.output_dir" , &config.build.output_dir ) ]
	{
		if value.trim().is_empty()
			|| value.contains( ':' )
			|| value.contains( '\n' )
			|| value.contains( '\r' )
		{
			bad( path , "must not be empty and must not contain : or a line break" );
		}
	}
	if !valid_restart( &docker.restart ) {
		bad( "docker.restart" , "must be no, always, unless-stopped, on-failure or on-failure:N" );
	}
	for ( path , value ) in
		[ ( "docker.memory" , &docker.memory ) , ( "docker.tmpfs_size" , &docker.tmpfs_size ) , ( "docker.worker_memory" , &docker.worker_memory ) ]
	{
		if !valid_size( value ) {
			bad( path , "must be digits with an optional b, k, m or g suffix, like 256m" );
		}
	}
	if !valid_cpus( &docker.cpus ) {
		bad( "docker.cpus" , "must be a positive number such as 1 or 0.5" );
	}
	if !valid_cpus( &docker.worker_cpus ) {
		bad( "docker.worker_cpus" , "must be a positive number such as 1 or 0.5" );
	}
	if docker.pids_limit <= 0 {
		bad( "docker.pids_limit" , "must be positive" );
	}

	// build
	let build = &config.build;
	if !valid_binary_name( &build.binary_name ) {
		bad(
			"build.binary_name",
			"must start with a letter or digit and hold only letters, digits, _ . and -",
		);
	}
	if build.targets.is_empty() {
		bad( "build.targets" , "must list at least one os/arch" );
	}
	for target in &build.targets {
		if !valid_target( target ) {
			bad(
				"build.targets",
				&format!( "entry \"{target}\" must be os/arch in lowercase letters and digits" ),
			);
		}
	}
	found
}

fn valid_repo( text: &str ) -> bool {
	if text.is_empty() {
		return true;
	}
	if text.contains( [ ' ' , '"' , '\'' , '<' , '>' , '\t' , '\n' ] ) {
		return false;
	}
	match url::Url::parse( text ) {
		Ok( url ) => {
			url.scheme() == "https"
				&& url.host_str().is_some_and( |host| !host.is_empty() )
				&& url.query().is_none()
				&& url.fragment().is_none()
				&& url.username().is_empty()
				&& url.password().is_none()
		}
		Err( _ ) => false,
	}
}

/// CFG-11: `http://` or `https://`, a hostname or an IP (IPv6 in brackets),
/// an optional port of up to five digits and an optional single trailing `/`.
pub fn valid_public_url( text: &str ) -> bool {
	if text.is_empty() {
		return true;
	}
	let Some( rest ) = text.strip_prefix( "https://" ).or_else( || text.strip_prefix( "http://" ) ) else {
		return false;
	};
	let rest = rest.strip_suffix( '/' ).unwrap_or( rest );
	let ( host , port ) = if let Some( inner ) = rest.strip_prefix( '[' ) {
		let Some( ( address , after ) ) = inner.split_once( ']' ) else { return false };
		if address.parse::<Ipv6Addr>().is_err() {
			return false;
		}
		match after {
			"" => ( address , None ),
			_ => match after.strip_prefix( ':' ) {
				Some( port ) => ( address , Some( port ) ),
				None => return false,
			},
		}
	} else {
		match rest.split_once( ':' ) {
			Some( ( host , port ) ) => ( host , Some( port ) ),
			None => ( rest , None ),
		}
	};
	if let Some( port ) = port
		&& ( port.is_empty() || port.len() > 5 || !port.bytes().all( |byte| byte.is_ascii_digit() ) )
	{
		return false;
	}
	if rest.starts_with( '[' ) {
		return true;
	}
	!host.is_empty()
		&& ( host.parse::<Ipv4Addr>().is_ok()
			|| host.split( '.' ).all( |label| {
				!label.is_empty()
					&& label
						.bytes()
						.all( |byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' )
			} ) )
}

/// One `trusted_proxies` entry: an address, or a range no wider than the
/// rule allows (CFG-11).
fn check_proxy( entry: &str ) -> Result<() , String> {
	let ( address , prefix ) = match entry.split_once( '/' ) {
		Some( ( address , prefix ) ) => ( address , Some( prefix ) ),
		None => ( entry , None ),
	};
	let ip: IpAddr = address
		.trim()
		.parse()
		.map_err( |_| format!( "entry \"{entry}\" must be an IP address or a CIDR range" ) )?;
	let Some( prefix ) = prefix else { return Ok( () ) };
	let bits: u32 = prefix
		.parse()
		.map_err( |_| format!( "entry \"{entry}\" must be an IP address or a CIDR range" ) )?;
	let ( longest , narrowest_allowed ) = match ip {
		IpAddr::V4( _ ) => ( 32 , 8 ),
		// An IPv4-mapped IPv6 range counts as IPv4: at least /104.
		IpAddr::V6( v6 ) if v6.to_ipv4_mapped().is_some() => ( 128 , 104 ),
		IpAddr::V6( _ ) => ( 128 , 16 ),
	};
	if bits > longest {
		return Err( format!( "entry \"{entry}\" has a prefix longer than {longest}" ) );
	}
	if bits < narrowest_allowed {
		return Err( format!(
			"entry \"{entry}\" is too wide: a range must be /{narrowest_allowed} or narrower"
		) );
	}
	Ok( () )
}

fn lowercase_name( text: &str ) -> bool {
	let bytes = text.as_bytes();
	let edge = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
	match ( bytes.first() , bytes.last() ) {
		( Some( &first ) , Some( &last ) ) if edge( first ) && edge( last ) => {
			bytes.iter().all( |&byte| edge( byte ) || matches!( byte , b'.' | b'_' | b'-' ) )
		}
		_ => false,
	}
}

fn valid_image( text: &str ) -> bool {
	let parts: Vec<&str> = text.split( '/' ).collect();
	parts.iter().enumerate().all( |( index , part )| {
		if index == 0 && parts.len() > 1 {
			match part.split_once( ':' ) {
				Some( ( host , port ) ) => {
					lowercase_name( host )
						&& !port.is_empty()
						&& port.bytes().all( |byte| byte.is_ascii_digit() )
				}
				None => lowercase_name( part ),
			}
		} else {
			lowercase_name( part )
		}
	} )
}

fn valid_container( text: &str ) -> bool {
	let mut chars = text.chars();
	chars.next().is_some_and( |first| first.is_ascii_alphanumeric() )
		&& chars.all( |ch| ch.is_ascii_alphanumeric() || matches!( ch , '_' | '.' | '-' ) )
}

fn valid_binary_name( text: &str ) -> bool {
	valid_container( text )
}

fn valid_restart( text: &str ) -> bool {
	match text {
		"no" | "always" | "unless-stopped" | "on-failure" => true,
		_ => text.strip_prefix( "on-failure:" ).is_some_and( |count| {
			!count.is_empty() && count.bytes().all( |byte| byte.is_ascii_digit() )
		} ),
	}
}

fn valid_size( text: &str ) -> bool {
	let digits = text.trim_end_matches( [ 'b' , 'B' , 'k' , 'K' , 'm' , 'M' , 'g' , 'G' ] );
	let suffix = &text[ digits.len().. ];
	!digits.is_empty() && digits.bytes().all( |byte| byte.is_ascii_digit() ) && suffix.len() <= 1
}

fn valid_cpus( text: &str ) -> bool {
	let ( whole , fraction ) = text.split_once( '.' ).unwrap_or( ( text , "0" ) );
	!whole.is_empty()
		&& whole.bytes().all( |byte| byte.is_ascii_digit() )
		&& !fraction.is_empty()
		&& fraction.bytes().all( |byte| byte.is_ascii_digit() )
		&& text.parse::<f64>().is_ok_and( |number| number > 0.0 )
}

fn valid_target( text: &str ) -> bool {
	text.split_once( '/' ).is_some_and( |( os , arch )| {
		let word = |part: &str| {
			!part.is_empty()
				&& part.bytes().all( |byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() )
		};
		word( os ) && word( arch )
	} )
}

#[cfg( test )]
mod tests {
	use super::*;

	#[test]
	fn public_url_accepts_origins_only() {
		for good in [
			"",
			"https://app.example.com",
			"http://localhost:8080",
			"https://app.example.com/",
			"http://127.0.0.1:1",
			"http://[::1]:8080",
			"https://[2001:db8::1]",
			"http://my_host-1.test",
		] {
			assert!( valid_public_url( good ) , "{good}" );
		}
		for bad in [
			"app.example.com",
			"ftp://x.com",
			"https://x.com/path",
			"https://x.com//",
			"https://x.com?q=1",
			"https://x.com#f",
			"https://user@x.com",
			"https://x.com:123456",
			"https://x.com:",
			"https://x .com",
			"https://x.com&calc",
			"https://",
			"https://[::1",
			"https://a..b",
		] {
			assert!( !valid_public_url( bad ) , "{bad}" );
		}
	}

	#[test]
	fn proxy_ranges_have_a_width_limit() {
		for good in
			[ "172.17.0.1" , "::1" , "10.0.0.0/8" , "10.1.0.0/16" , "2001::/16" , "::ffff:10.0.0.0/104" ]
		{
			assert!( check_proxy( good ).is_ok() , "{good}" );
		}
		for bad in [
			"10.0.0.0/7",
			"172.16.0.0/4",
			"2001::/15",
			"::ffff:0:0/96",
			"x",
			"1.2.3.4/33",
			"1.2.3.4/x",
		] {
			assert!( check_proxy( bad ).is_err() , "{bad}" );
		}
	}

	#[test]
	fn shell_bound_values_are_held_to_patterns() {
		assert!( valid_image( "myapp" ) && valid_image( "registry:5000/team/my.app" ) );
		assert!(
			!valid_image( "MyApp" ) && !valid_image( "a b" ) && !valid_image( "-a" ) && !valid_image( "" )
		);
		assert!(
			valid_restart( "on-failure:3" )
				&& !valid_restart( "on-failure:" )
				&& !valid_restart( "sometimes" )
		);
		assert!(
			valid_size( "256m" )
				&& valid_size( "16M" )
				&& valid_size( "100" )
				&& !valid_size( "1.5g" )
				&& !valid_size( "m" )
		);
		assert!(
			valid_cpus( "1" )
				&& valid_cpus( "0.5" )
				&& !valid_cpus( "0" )
				&& !valid_cpus( "a" )
				&& !valid_cpus( "1." )
		);
		assert!(
			valid_target( "linux/amd64" ) && !valid_target( "Linux/amd64" ) && !valid_target( "linux" )
		);
		assert!( valid_container( "my-app_1" ) && !valid_container( "-x" ) && !valid_container( "a b" ) );
	}

	#[test]
	fn repo_is_an_https_origin_without_extras() {
		assert!( valid_repo( "" ) && valid_repo( "https://github.com/you/app" ) );
		for bad in [
			"http://github.com/x",
			"https://github.com/x?y=1",
			"https://github.com/x#z",
			"https://u@github.com/x",
			"https://github.com/a b",
			"github.com/x",
		] {
			assert!( !valid_repo( bad ) , "{bad}" );
		}
	}
}
