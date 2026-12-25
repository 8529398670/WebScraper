//! The store (spec 02): named buckets of JSON records in one redb file.
//!
//! Only this module touches the storage engine. Models work inside a
//! transaction with plain structs; sealing at rest happens here, so no model
//! can forget it (DATA-3).

mod file;
mod migrate;

use std::cell::RefCell;
use std::fs;
use std::path::{ Path , PathBuf };
use std::sync::{ Condvar , Mutex };
use std::time::{ Duration , Instant };

use redb::{ Database , ReadableDatabase , ReadableTable , TableDefinition , TableError };
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::encryption::Key;
use crate::errors::{ Context , Result };

pub use file::{ SealedField , check_file , is_open_elsewhere , rekey_file };
pub use migrate::Migration;

/// How long a writer waits for another, and an opener for the file's lock
/// (DATA-35).
const LOCK_WAIT: Duration = Duration::from_secs( 5 );

/// A page cache per database: small, because an instance is.
const CACHE_BYTES: usize = 16 << 20;

/// The sealing marker's value: records are bound to their place (DATA-30).
const SEALING: &str = "2";

type Table = TableDefinition<'static , &'static [ u8 ] , &'static [ u8 ]>;

/// Unsealed facts about the file itself: its schema version and sealing.
const SCHEMA: Table = TableDefinition::new( "schema" );
const SEQUENCES: TableDefinition<'static , &'static str , u64> = TableDefinition::new( "sequences" );

/// A named map from a key to one JSON record.
#[derive( Debug , Clone , Copy , PartialEq , Eq )]
pub struct Bucket( pub &'static str );

impl Bucket {
	const fn table( self ) -> Table {
		TableDefinition::new( self.0 )
	}
}

pub const USERS: Bucket = Bucket( "users" );
pub const SESSIONS: Bucket = Bucket( "sessions" );
pub const LOGIN_TOKENS: Bucket = Bucket( "login_tokens" );
pub const SIGN_IN_CHALLENGES: Bucket = Bucket( "sign_in_challenges" );
pub const API_KEYS: Bucket = Bucket( "api_keys" );
pub const INVITE_LINKS: Bucket = Bucket( "invite_links" );
pub const VIEW_LINKS: Bucket = Bucket( "view_links" );
pub const MIRRORS: Bucket = Bucket( "mirrors" );
pub const MIRROR_LINKS: Bucket = Bucket( "mirror_links" );
pub const FILES: Bucket = Bucket( "files" );
pub const WEBHOOKS: Bucket = Bucket( "webhooks" );
pub const WEBHOOK_DELIVERIES: Bucket = Bucket( "webhook_deliveries" );
pub const JOBS: Bucket = Bucket( "jobs" );
pub const IP_NAMES: Bucket = Bucket( "ip_names" );
pub const META: Bucket = Bucket( "meta" );
/// How to read one website, by host name.
pub const SITES: Bucket = Bucket( "sites" );
/// The method that last worked for a host, when a simpler one did not.
pub const LEARNED: Bucket = Bucket( "learned" );
/// The registry of instances. Only `control.db` uses it.
pub const INSTANCES: Bucket = Bucket( "instances" );

/// Every bucket, all created when a database is opened, a cut-out feature's
/// included (DATA-2). An app adds its own here.
pub const BUCKETS: &[ Bucket ] = &[
	USERS,
	SESSIONS,
	LOGIN_TOKENS,
	SIGN_IN_CHALLENGES,
	API_KEYS,
	INVITE_LINKS,
	VIEW_LINKS,
	MIRRORS,
	MIRROR_LINKS,
	FILES,
	WEBHOOKS,
	WEBHOOK_DELIVERIES,
	JOBS,
	IP_NAMES,
	META,
	SITES,
	LEARNED,
	INSTANCES,
];

/// A record's key: an account id, or text (DATA-6).
pub trait RecordKey {
	fn key_bytes( &self ) -> Vec<u8>;
}

impl RecordKey for u64 {
	fn key_bytes( &self ) -> Vec<u8> {
		self.to_be_bytes().to_vec()
	}
}

impl RecordKey for str {
	fn key_bytes( &self ) -> Vec<u8> {
		self.as_bytes().to_vec()
	}
}

impl RecordKey for String {
	fn key_bytes( &self ) -> Vec<u8> {
		self.as_bytes().to_vec()
	}
}

impl RecordKey for [ u8 ] {
	fn key_bytes( &self ) -> Vec<u8> {
		self.to_vec()
	}
}

impl RecordKey for Vec<u8> {
	fn key_bytes( &self ) -> Vec<u8> {
		self.clone()
	}
}

impl<K: RecordKey + ?Sized> RecordKey for &K {
	fn key_bytes( &self ) -> Vec<u8> {
		( **self ).key_bytes()
	}
}

/// How a database is opened.
#[derive( Clone )]
pub struct Options {
	/// The key everything in this database derives from: `secret.key` for
	/// `control.db`, the instance's root key for an instance (INST-11).
	pub root: Key,
	/// `server.encrypt_at_rest`.
	pub encrypt: bool,
	/// The steps this database has to have run, oldest first.
	pub migrations: &'static [ Migration ],
}

/// The steps for an instance's database. Append only: a step that has shipped
/// is never edited, moved or removed (DATA-25).
pub const INSTANCE_MIGRATIONS: &[ Migration ] = &[];

/// The steps for `control.db`.
pub const CONTROL_MIGRATIONS: &[ Migration ] = &[];

/// Another process has the database open.
#[derive( Debug , Clone , thiserror::Error )]
#[error( "{} is in use: is another server running?" , .0.display() )]
pub struct InUse( pub PathBuf );

/// Another writer held the database for too long.
#[derive( Debug , Clone , Copy , thiserror::Error )]
#[error( "the database is busy: a writer waited too long" )]
pub struct Busy;

/// One open database file.
pub struct Store {
	db: Database,
	path: PathBuf,
	root: Key,
	seal: Option<Key>,
	writer: Gate,
}

impl Store {
	/// Opens the file, making it if it is not there, and brings its schema up
	/// to date before anything reads it.
	pub fn open( path: &Path , options: &Options ) -> Result<Store> {
		let is_new = !path.exists();
		if let Some( folder ) = path.parent() {
			create_private_dir( folder )?;
		}
		let store = Store {
			db: open_database( path )?,
			path: path.to_path_buf(),
			root: options.root.clone(),
			seal: options.encrypt.then( || options.root.subkey( "db" ) ),
			writer: Gate::default(),
		};
		set_private( path )?;
		store.prepare( is_new , options.migrations )?;
		Ok( store )
	}

	/// The key this database's own fields are sealed under: `totp`, `files`,
	/// `webhooks`, `logs`.
	pub fn key( &self , purpose: &str ) -> Key {
		self.root.subkey( purpose )
	}

	/// Runs `work` on one fixed moment of the database.
	pub fn read<R>( &self , work: impl FnOnce( &Tx ) -> Result<R> ) -> Result<R> {
		let tx = Tx {
			inner: Inner::Read( self.db.begin_read()? ),
			store: self,
			after_commit: RefCell::default(),
		};
		work( &tx )
	}

	/// Runs `work` as the only writer and commits what it did, unless it
	/// fails. Slow work (bcrypt, network, files) does not belong inside:
	/// every other writer waits (DATA-33).
	pub fn write<R>( &self , work: impl FnOnce( &Tx ) -> Result<R> ) -> Result<R> {
		let _turn = self.writer.enter()?;
		let tx = Tx {
			inner: Inner::Write( self.db.begin_write()? ),
			store: self,
			after_commit: RefCell::default(),
		};
		let result = work( &tx )?;
		let Tx { inner , after_commit , .. } = tx;
		if let Inner::Write( raw ) = inner {
			raw.commit()?;
		}
		drop( _turn );
		for run in after_commit.into_inner() {
			run();
		}
		Ok( result )
	}

	/// Runs `work` as a write and throws everything it did away.
	pub fn dry_run<R>( &self , work: impl FnOnce( &Tx ) -> Result<R> ) -> Result<R> {
		let _turn = self.writer.enter()?;
		let tx = Tx {
			inner: Inner::Write( self.db.begin_write()? ),
			store: self,
			after_commit: RefCell::default(),
		};
		let result = work( &tx );
		if let Inner::Write( raw ) = tx.inner {
			raw.abort()?;
		}
		result
	}

	/// Copies one moment of the database into a new file, sealed as it is,
	/// while the server goes on working (DATA-36).
	pub fn snapshot( &self , to: &Path ) -> Result<()> {
		file::copy( &self.db , to )
	}

	fn prepare( &self , is_new: bool , migrations: &'static [ Migration ] ) -> Result<()> {
		let raw = self.db.begin_write()?;
		for bucket in BUCKETS {
			raw.open_table( bucket.table() )?;
		}
		raw.open_table( SEQUENCES )?;
		let mut schema = raw.open_table( SCHEMA )?;
		if is_new {
			schema.insert( b"sealing".as_slice() , SEALING.as_bytes() )?;
			schema.insert( b"version".as_slice() , migrations.len().to_string().as_bytes() )?;
		}
		drop( schema );
		raw.commit()?;
		migrate::run( self , migrations )
	}

	/// The number of migration steps that have run on this database.
	pub fn schema_version( &self ) -> Result<usize> {
		file::schema_version( &self.db )
	}
}

enum Inner {
	Read( redb::ReadTransaction ),
	Write( redb::WriteTransaction ),
}

/// One transaction: a fixed moment to read, or the only writer's turn.
pub struct Tx<'s> {
	inner: Inner,
	store: &'s Store,
	after_commit: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl<'s> Tx<'s> {
	/// See [`Store::key`].
	pub fn key( &self , purpose: &str ) -> Key {
		self.store.key( purpose )
	}

	/// Runs `work` once this write has committed, and never if it does not.
	pub fn after_commit( &self , work: impl FnOnce() + 'static ) {
		self.after_commit.borrow_mut().push( Box::new( work ) );
	}

	pub fn get<T: DeserializeOwned>(
		&self,
		bucket: Bucket,
		key: impl RecordKey,
	) -> Result<Option<T>> {
		let key = key.key_bytes();
		let raw = match &self.inner {
			Inner::Read( tx ) => {
				tx.open_table( bucket.table() )?.get( key.as_slice() )?.map( |v| v.value().to_vec() )
			}
			Inner::Write( tx ) => {
				tx.open_table( bucket.table() )?.get( key.as_slice() )?.map( |v| v.value().to_vec() )
			}
		};
		raw.map( |raw| decode( bucket , &key , &raw , self.store.seal.as_ref() ) ).transpose()
	}

	pub fn put( &self , bucket: Bucket , key: impl RecordKey , record: &impl Serialize ) -> Result<()> {
		let key = key.key_bytes();
		let raw = encode( bucket , &key , record , self.store.seal.as_ref() )?;
		self.writer()?.open_table( bucket.table() )?.insert( key.as_slice() , raw.as_slice() )?;
		Ok( () )
	}

	/// Removes a record. Answers whether it was there.
	pub fn delete( &self , bucket: Bucket , key: impl RecordKey ) -> Result<bool> {
		let key = key.key_bytes();
		let removed = self.writer()?.open_table( bucket.table() )?.remove( key.as_slice() )?.is_some();
		Ok( removed )
	}

	/// Every record with its key, in key order.
	pub fn entries<T: DeserializeOwned>( &self , bucket: Bucket ) -> Result<Vec<( Vec<u8> , T )>> {
		self.entries_from( bucket , b"" )
	}

	/// Every record whose key starts with `prefix`, with its key, in key order.
	pub fn entries_from<T: DeserializeOwned>(
		&self,
		bucket: Bucket,
		prefix: &[ u8 ],
	) -> Result<Vec<( Vec<u8> , T )>> {
		// The rows are taken out before any is opened, so a caller may write
		// to the bucket it is walking.
		let raw = match &self.inner {
			Inner::Read( tx ) => rows_from( &tx.open_table( bucket.table() )? , prefix )?,
			Inner::Write( tx ) => rows_from( &tx.open_table( bucket.table() )? , prefix )?,
		};
		raw.into_iter()
			.map( |( key , value )| {
				let record = decode( bucket , &key , &value , self.store.seal.as_ref() )?;
				Ok( ( key , record ) )
			} )
			.collect()
	}

	/// Every record, in key order.
	pub fn list<T: DeserializeOwned>( &self , bucket: Bucket ) -> Result<Vec<T>> {
		Ok( self.entries( bucket )?.into_iter().map( |( _ , record )| record ).collect() )
	}

	/// The first record, in key order, that `wanted` accepts.
	pub fn find<T: DeserializeOwned>(
		&self,
		bucket: Bucket,
		mut wanted: impl FnMut( &T ) -> bool,
	) -> Result<Option<T>> {
		Ok( self.list( bucket )?.into_iter().find( |record| wanted( record ) ) )
	}

	/// Changes one record in place and answers how it is now, or `None` when
	/// it is not there. A failing `change` leaves it as it was.
	pub fn update<T: Serialize + DeserializeOwned>(
		&self,
		bucket: Bucket,
		key: impl RecordKey,
		change: impl FnOnce( &mut T ) -> Result<()>,
	) -> Result<Option<T>> {
		let key = key.key_bytes();
		let Some( mut record ) = self.get::<T>( bucket , key.as_slice() )? else { return Ok( None ) };
		change( &mut record )?;
		self.put( bucket , key.as_slice() , &record )?;
		Ok( Some( record ) )
	}

	/// Deletes every record `doomed` accepts and answers how many.
	pub fn delete_where<T: DeserializeOwned>(
		&self,
		bucket: Bucket,
		mut doomed: impl FnMut( &T ) -> bool,
	) -> Result<usize> {
		let mut removed = 0;
		for ( key , record ) in self.entries::<T>( bucket )? {
			if doomed( &record ) {
				self.delete( bucket , key.as_slice() )?;
				removed += 1;
			}
		}
		Ok( removed )
	}

	/// The next id in a bucket's sequence: from 1, only growing, never reused
	/// (DATA-7).
	pub fn next_id( &self , bucket: Bucket ) -> Result<u64> {
		let mut sequences = self.writer()?.open_table( SEQUENCES )?;
		let next = sequences.get( bucket.0 )?.map_or( 0 , |last| last.value() ) + 1;
		sequences.insert( bucket.0 , next )?;
		Ok( next )
	}

	fn writer( &self ) -> Result<&redb::WriteTransaction> {
		match &self.inner {
			Inner::Write( tx ) => Ok( tx ),
			Inner::Read( _ ) => anyhow::bail!( "a write inside a read transaction" ),
		}
	}
}

type Rows = Vec<( Vec<u8> , Vec<u8> )>;

fn rows_from(
	table: &impl ReadableTable<&'static [ u8 ] , &'static [ u8 ]>,
	prefix: &[ u8 ],
) -> Result<Rows> {
	let mut rows = Vec::new();
	for row in table.range( prefix.. )? {
		let ( key , value ) = row?;
		if !key.value().starts_with( prefix ) {
			break;
		}
		rows.push( ( key.value().to_vec() , value.value().to_vec() ) );
	}
	Ok( rows )
}

/// What a sealed record is bound to: its bucket and key, so one moved
/// elsewhere does not open (DATA-26).
fn bound( bucket: Bucket , key: &[ u8 ] ) -> Vec<u8> {
	[ bucket.0.as_bytes() , &[ 0 ] , key ].concat()
}

fn encode(
	bucket: Bucket,
	key: &[ u8 ],
	record: &impl Serialize,
	seal: Option<&Key>,
) -> Result<Vec<u8>> {
	let plain = serde_json::to_vec( record )?;
	Ok( match seal {
		Some( seal ) => seal.seal( &plain , &bound( bucket , key ) ),
		None => plain,
	} )
}

fn decode<T: DeserializeOwned>(
	bucket: Bucket,
	key: &[ u8 ],
	raw: &[ u8 ],
	seal: Option<&Key>,
) -> Result<T> {
	let plain = match seal {
		Some( seal ) => &seal.open( raw , &bound( bucket , key ) ).with_context( || {
			format!( "a record in {} does not open: this is probably the wrong secret.key" , bucket.0 )
		} )?,
		None => raw,
	};
	serde_json::from_slice( plain ).with_context( || {
		format!(
			"a record in {} does not read: was server.encrypt_at_rest changed on this database?",
			bucket.0
		)
	} )
}

fn open_database( path: &Path ) -> Result<Database> {
	let started = Instant::now();
	loop {
		match Database::builder().set_cache_size( CACHE_BYTES ).create( path ) {
			Ok( db ) => return Ok( db ),
			Err( redb::DatabaseError::DatabaseAlreadyOpen ) => {
				if started.elapsed() >= LOCK_WAIT {
					return Err( InUse( path.to_path_buf() ).into() );
				}
				std::thread::sleep( Duration::from_millis( 50 ) );
			}
			Err( err ) => {
				return Err( err ).with_context( || format!( "could not open {}" , path.display() ) );
			}
		}
	}
}

/// Lets one writer in at a time and gives up on a turn that does not come.
#[derive( Default )]
struct Gate {
	taken: Mutex<bool>,
	freed: Condvar,
}

struct Turn<'g>( &'g Gate );

impl Gate {
	fn enter( &self ) -> Result<Turn<'_>> {
		let taken = self.taken.lock().unwrap_or_else( |poisoned| poisoned.into_inner() );
		let ( mut taken , waited ) = self
			.freed
			.wait_timeout_while( taken , LOCK_WAIT , |taken| *taken )
			.unwrap_or_else( |poisoned| poisoned.into_inner() );
		if waited.timed_out() && *taken {
			return Err( Busy.into() );
		}
		*taken = true;
		Ok( Turn( self ) )
	}
}

impl Drop for Turn<'_> {
	fn drop( &mut self ) {
		*self.0.taken.lock().unwrap_or_else( |poisoned| poisoned.into_inner() ) = false;
		self.0.freed.notify_one();
	}
}

/// Makes a folder and its parents, readable by this user only.
pub fn create_private_dir( folder: &Path ) -> Result<()> {
	let mut builder = fs::DirBuilder::new();
	builder.recursive( true );
	#[cfg( unix )]
	std::os::unix::fs::DirBuilderExt::mode( &mut builder , 0o700 );
	builder.create( folder ).with_context( || format!( "could not make {}" , folder.display() ) )
}

/// Leaves a file readable by this user only.
pub fn set_private( path: &Path ) -> Result<()> {
	#[cfg( unix )]
	fs::set_permissions( path , std::os::unix::fs::PermissionsExt::from_mode( 0o600 ) )
		.with_context( || format!( "could not restrict {}" , path.display() ) )?;
	#[cfg( not( unix ) )]
	let _ = path;
	Ok( () )
}

fn missing_table( err: &TableError ) -> bool {
	matches!( err , TableError::TableDoesNotExist( _ ) )
}
