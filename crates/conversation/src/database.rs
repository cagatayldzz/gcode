//! The database the conversations are kept in: one file for each folder, shared by every running app.

use std::{
  cell::RefCell,
  collections::{hash_map::DefaultHasher, HashMap},
  hash::{Hash as _, Hasher as _},
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicU64, Ordering},
    LazyLock, Mutex, PoisonError,
  },
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use turso::{transaction::TransactionBehavior, Builder, Connection, Database};

/// The file of the database, inside the folder of the conversations.
pub(crate) const FILE: &str = "conversations.db";

/// The files the engine keeps for one database, by what follows its name.
#[cfg(unix)]
const COMPANIONS: [&str; 3] = ["", "-wal", "-tshm"];

/// How long a statement waits for another writer before it gives up.
const BUSY: Duration = Duration::from_secs(5);

/// How often opening is tried: two apps that start at once lock each other out for a moment.
const ATTEMPTS: u32 = 50;

/// The wait between two tries to open.
const PAUSE: Duration = Duration::from_millis(20);

/// The statement that makes the table of the conversations.
const CREATE_CONVERSATIONS: &str = include_str!("sql/create_conversations.sql");

/// The statement that makes the table of their entries.
const CREATE_ITEMS: &str = include_str!("sql/create_items.sql");

/// The statement that makes the table of the files taken in.
const CREATE_FILES: &str = include_str!("sql/create_files.sql");

/// Reads which files of earlier versions were taken in, and as of when.
const SELECT_FILES: &str = include_str!("sql/select_files.sql");

/// Notes that a file was taken in.
const UPSERT_FILE: &str = include_str!("sql/upsert_file.sql");

/// Forgets the file of a deleted conversation.
const DELETE_FILE: &str = include_str!("sql/delete_file.sql");

/// Reads the format, the revision and the fields of one conversation.
const SELECT_CONVERSATION: &str = include_str!("sql/select_conversation.sql");

/// Reads the entries of one conversation, in order.
const SELECT_ITEMS: &str = include_str!("sql/select_items.sql");

/// Reads which conversations there are and when each was saved.
const SELECT_REVISIONS: &str = include_str!("sql/select_revisions.sql");

/// Reads when one conversation was saved.
const SELECT_SAVED: &str = include_str!("sql/select_saved.sql");

/// Reads the fields of every conversation.
const SELECT_HEADERS: &str = include_str!("sql/select_headers.sql");

/// Reads the entries of every conversation. Their order does not matter to a search, and asking for none keeps the engine from
/// sorting them.
const SELECT_BODIES: &str = include_str!("sql/select_bodies.sql");

/// Writes the fields of one conversation.
const UPSERT_CONVERSATION: &str = include_str!("sql/upsert_conversation.sql");

/// The statement that makes the table of what is known of each transcript without its entries.
const CREATE_DIGESTS: &str = include_str!("sql/create_digests.sql");

/// Reads the digest of one conversation, with the revision it was made of.
const SELECT_DIGEST: &str = include_str!("sql/select_digest.sql");

/// Writes the digest of one conversation.
const UPSERT_DIGEST: &str = include_str!("sql/upsert_digest.sql");

/// Deletes the digest of one conversation.
const DELETE_DIGEST: &str = include_str!("sql/delete_digest.sql");

/// Writes one entry.
const UPSERT_ITEM: &str = include_str!("sql/upsert_item.sql");

/// Deletes the entries from a position on.
const TRIM_ITEMS: &str = include_str!("sql/trim_items.sql");

/// Deletes the fields of one conversation.
const DELETE_CONVERSATION: &str = include_str!("sql/delete_conversation.sql");

/// The databases this run has opened, by file. Opening one again for every save would cost more than the save.
static OPEN: LazyLock<Mutex<HashMap<PathBuf, Database>>> = LazyLock::new(Mutex::default);

/// The rows this process has read from its conversation databases, for measurements.
static ROWS_READ: AtomicU64 = AtomicU64::new(0);

/// The rows read from the conversation databases since this process started. Measurements take the difference around the work
/// they look at.
pub fn rows_read() -> u64 {
  ROWS_READ.load(Ordering::Relaxed)
}

/// Counts rows a statement handed back.
fn count_rows(rows: usize) {
  ROWS_READ.fetch_add(rows as u64, Ordering::Relaxed);
}

/// What a test runs while a read is between its two statements.
type Pause = Box<dyn FnOnce()>;

// The pause of each thread, so that tests running side by side do not take each other's.
thread_local! {
  static BETWEEN_READS: RefCell<Option<Pause>> = const { RefCell::new(None) };
}

/// Runs `pause` once, in the next read of this thread that has the fields of a conversation and not yet its entries. It is there
/// for tests, which have no other way to write at exactly that moment.
pub fn between_reads(pause: impl FnOnce() + 'static) {
  BETWEEN_READS.set(Some(Box::new(pause)));
}

/// Runs the pause a test has set, if any. It is taken out before it runs, so that the pause may set the next one.
fn pause_between_reads() {
  if let Some(pause) = BETWEEN_READS.take() {
    pause();
  }
}

/// One conversation as its rows hold it: the fields and the entries apart, each as JSON.
pub(crate) struct Row {
  pub version: u64,
  /// When it was written, in nanoseconds; it tells a changed conversation from an unchanged one.
  pub saved: u64,
  pub header: String,
  pub items: Vec<String>,
}

/// Words a failure of the engine for the user.
fn failed(error: turso::Error) -> String {
  format!("The conversation database failed: {error}.")
}

/// The time now, in nanoseconds since 1970.
pub(crate) fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| u64::try_from(time.as_nanos()).unwrap_or(u64::MAX))
}

/// Leaves the files of the database readable by the user only, as the engine makes them with the usual mode.
#[cfg(unix)]
fn keep_private(path: &Path) {
  use std::os::unix::fs::PermissionsExt as _;
  for companion in COMPANIONS {
    let mut name = path.as_os_str().to_owned();
    name.push(companion);
    // A file the engine has not made yet has nothing to protect.
    let _ = std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600));
  }
}

/// Opens the database at `path` and makes its tables.
async fn create(path: &str) -> turso::Result<Database> {
  // Without the multiprocess log the first app would lock every other one out.
  let builder = Builder::new_local(path).experimental_multiprocess_wal(true);
  // The default file access of the engine on Windows cannot share that log between processes and refuses to open; its completion
  // port backend can.
  let builder = if cfg!(windows) { builder.with_io("experimental_win_iocp") } else { builder };
  let database = builder.build().await?;
  let connection = database.connect()?;
  connection.busy_timeout(BUSY)?;
  connection.execute(CREATE_CONVERSATIONS, ()).await?;
  connection.execute(CREATE_ITEMS, ()).await?;
  connection.execute(CREATE_FILES, ()).await?;
  connection.execute(CREATE_DIGESTS, ()).await?;
  Ok(database)
}

/// A connection to the database of `folder`, which is made when it is not there.
pub(crate) async fn connect(folder: &Path) -> Result<Connection, String> {
  let path = folder.join(FILE);
  let cached = {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    // A database whose file was deleted under the app is opened anew. The old handle is let go of first: the engine refuses a
    // second one for a path while the first is alive.
    if !path.exists() {
      open.remove(&path);
    }
    open.get(&path).cloned()
  };
  let database = match cached {
    Some(database) => database,
    None => {
      std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
      let name = path.to_str().ok_or("The path of the conversation database is not valid UTF-8.")?;
      let mut attempt = 1;
      let database = loop {
        match create(name).await {
          Ok(database) => break database,
          Err(error) if attempt == ATTEMPTS => return Err(failed(error)),
          Err(_) => {
            attempt += 1;
            std::thread::sleep(PAUSE);
          }
        }
      };
      // Only Unix has file modes to tighten.
      #[cfg(unix)]
      keep_private(&path);
      OPEN.lock().unwrap_or_else(PoisonError::into_inner).insert(path, database.clone());
      database
    }
  };
  let connection = database.connect().map_err(failed)?;
  connection.busy_timeout(BUSY).map_err(failed)?;
  Ok(connection)
}

/// The rows of one conversation, if it is there, all of one revision: another app may save or delete it at any moment.
pub(crate) async fn read_snapshot(connection: &mut Connection, id: &str) -> Result<Option<Row>, String> {
  // The two statements of a read see the same revision only inside one transaction. A deferred one takes no write lock, so it
  // neither waits for a writer nor holds one up.
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred).await.map_err(failed)?;
  // On a failure it is dropped, and the next transaction of the connection rolls it back first.
  let row = read(&transaction, id).await?;
  transaction.commit().await.map_err(failed)?;
  Ok(row)
}

/// The row of a conversation's fields, still without entries.
fn fields_of(row: &turso::Row) -> Result<Row, String> {
  Ok(Row {
    version: row.get::<i64>(0).map_err(failed)?.unsigned_abs(),
    saved: row.get::<i64>(1).map_err(failed)?.unsigned_abs(),
    header: row.get(2).map_err(failed)?,
    items: Vec::new(),
  })
}

/// The fields of one conversation as a row without entries, if it is there.
async fn read_fields(connection: &Connection, id: &str) -> Result<Option<Row>, String> {
  let mut statement = connection.prepare_cached(SELECT_CONVERSATION).await.map_err(failed)?;
  let mut rows = statement.query((id,)).await.map_err(failed)?;
  let mut found = None;
  while let Some(row) = rows.next().await.map_err(failed)? {
    found = Some(fields_of(&row)?);
    count_rows(1);
  }
  Ok(found)
}

/// The rows of one conversation, if it is there. The caller holds the transaction that keeps them of one revision.
async fn read(connection: &Connection, id: &str) -> Result<Option<Row>, String> {
  // Both statements are kept by the connection: reading a whole list runs them once for each conversation, and preparing them
  // anew each time costs much more than taking them from the cache.
  let mut statement = connection.prepare_cached(SELECT_CONVERSATION).await.map_err(failed)?;
  let mut rows = statement.query((id,)).await.map_err(failed)?;
  let Some(row) = rows.next().await.map_err(failed)? else { return Ok(None) };
  let mut found = fields_of(&row)?;
  // The first statement is finished before the next one starts.
  while rows.next().await.map_err(failed)?.is_some() {}
  count_rows(1);
  pause_between_reads();
  let mut statement = connection.prepare_cached(SELECT_ITEMS).await.map_err(failed)?;
  let mut rows = statement.query((id,)).await.map_err(failed)?;
  while let Some(row) = rows.next().await.map_err(failed)? {
    found.items.push(row.get(0).map_err(failed)?);
  }
  count_rows(found.items.len());
  Ok(Some(found))
}

/// The fields of one conversation, and its digest when that is of the same revision. The entries are not read.
pub(crate) async fn read_listing(connection: &mut Connection, id: &str) -> Result<Option<(Row, Option<String>)>, String> {
  // One transaction, so that the digest belongs to the fields read with it.
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred).await.map_err(failed)?;
  let found = match read_fields(&transaction, id).await? {
    Some(fields) => {
      let mut statement = transaction.prepare_cached(SELECT_DIGEST).await.map_err(failed)?;
      let mut rows = statement.query((id,)).await.map_err(failed)?;
      let mut digest = None;
      while let Some(row) = rows.next().await.map_err(failed)? {
        // A save leaves the digest behind the conversation, which tells that it is stale.
        if row.get::<i64>(0).map_err(failed)?.unsigned_abs() == fields.saved {
          digest = Some(row.get(1).map_err(failed)?);
        }
      }
      Some((fields, digest))
    }
    None => None,
  };
  transaction.commit().await.map_err(failed)?;
  Ok(found)
}

/// Notes the digest of the revision `saved` of a conversation.
pub(crate) async fn note_digest(connection: &Connection, id: &str, saved: u64, digest: &str) -> Result<(), String> {
  connection.execute(UPSERT_DIGEST, (id, saved as i64, digest)).await.map(drop).map_err(failed)
}

/// Replaces the fields of a conversation that is there and leaves its entries as they are. `change` gets the fields that are
/// there and answers with what is to be there; `digest` is noted for it, as the entries are still the ones it was made of.
pub(crate) async fn replace_fields(folder: &Path, id: &str, digest: &str, change: impl FnOnce(&Row) -> Result<Row, String>) -> Result<(), String> {
  let mut connection = connect(folder).await?;
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate).await.map_err(failed)?;
  // Writing the fields of one that was deleted would bring it back without its entries.
  let Some(existing) = read_fields(&transaction, id).await? else { return Err("The conversation is not saved any more.".into()) };
  let row = change(&existing)?;
  transaction.execute(UPSERT_CONVERSATION, (id, row.version as i64, row.saved as i64, row.header.as_str())).await.map_err(failed)?;
  transaction.execute(UPSERT_DIGEST, (id, row.saved as i64, digest)).await.map_err(failed)?;
  transaction.commit().await.map_err(failed)
}

/// Hands the fields and then the entries of every conversation to `visit`, one row at a time, so that only one row is held. All of
/// them are of one revision of the database: a text that moves from one conversation to another is not missed. A row that cannot
/// be read is an error, after which the caller knows only a part.
pub(crate) async fn visit_texts(connection: &mut Connection, visit: &mut dyn FnMut(&str)) -> Result<(), String> {
  // A deferred transaction takes no write lock, so writers go on while the rows are read.
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred).await.map_err(failed)?;
  for statement in [SELECT_HEADERS, SELECT_BODIES] {
    let mut rows = transaction.query(statement, ()).await.map_err(failed)?;
    while let Some(row) = rows.next().await.map_err(failed)? {
      count_rows(1);
      visit(&row.get::<String>(0).map_err(failed)?);
    }
    pause_between_reads();
  }
  transaction.commit().await.map_err(failed)
}

/// A number for each conversation, as a statement that selects an id and a number answers.
async fn numbers(connection: &Connection, statement: &str) -> Result<HashMap<String, u64>, String> {
  let mut rows = connection.query(statement, ()).await.map_err(failed)?;
  let mut found = HashMap::new();
  while let Some(row) = rows.next().await.map_err(failed)? {
    count_rows(1);
    found.insert(row.get::<String>(0).map_err(failed)?, row.get::<i64>(1).map_err(failed)?.unsigned_abs());
  }
  Ok(found)
}

/// Which conversations there are, and when each was saved.
pub(crate) async fn revisions(connection: &Connection) -> Result<HashMap<String, u64>, String> {
  numbers(connection, SELECT_REVISIONS).await
}

/// The time each file that was taken in had then.
pub(crate) async fn files(connection: &Connection) -> Result<HashMap<String, u64>, String> {
  numbers(connection, SELECT_FILES).await
}

/// Notes the time of a file that was taken in.
pub(crate) async fn note_file(connection: &Connection, id: &str, modified: u64) -> Result<(), String> {
  connection.execute(UPSERT_FILE, (id, modified as i64)).await.map(drop).map_err(failed)
}

/// Replaces the rows of one conversation in a single step. `change` gets what is there and answers with what is to be there; only
/// the entries that differ are written, so that a long conversation costs no more to save than a short one.
pub(crate) async fn replace(folder: &Path, id: &str, change: impl FnOnce(Option<&Row>) -> Result<Row, String>) -> Result<(), String> {
  let mut connection = connect(folder).await?;
  // The write lock is taken before the read, so that no other app writes in between. Dropping it on a failure rolls back.
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate).await.map_err(failed)?;
  let existing = read(&transaction, id).await?;
  let row = change(existing.as_ref())?;
  let before = existing.as_ref().map_or(&[][..], |existing| existing.items.as_slice());
  for (position, body) in row.items.iter().enumerate().filter(|(position, body)| before.get(*position) != Some(*body)) {
    transaction.execute(UPSERT_ITEM, (id, position as i64, body.as_str())).await.map_err(failed)?;
  }
  if before.len() > row.items.len() {
    transaction.execute(TRIM_ITEMS, (id, row.items.len() as i64)).await.map_err(failed)?;
  }
  transaction.execute(UPSERT_CONVERSATION, (id, row.version as i64, row.saved as i64, row.header.as_str())).await.map_err(failed)?;
  transaction.commit().await.map_err(failed)
}

/// What this process last wrote of one conversation: enough to tell which entries differ without reading them back.
struct Written {
  saved: u64,
  items: Vec<u64>,
}

/// The last write of each conversation by this process.
static WRITTEN: LazyLock<Mutex<HashMap<(PathBuf, String), Written>>> = LazyLock::new(Mutex::default);

/// A short mark of one entry, for comparing it with what was written before.
fn fingerprint(body: &str) -> u64 {
  let mut hasher = DefaultHasher::new();
  body.hash(&mut hasher);
  hasher.finish()
}

/// Notes that the rows of `id` are exactly `row`, so that the next save of it can leave what did not change unread.
pub(crate) fn remember(folder: &Path, id: &str, row: &Row) {
  let written = Written { saved: row.saved, items: row.items.iter().map(|item| fingerprint(item)).collect() };
  WRITTEN.lock().unwrap_or_else(PoisonError::into_inner).insert((folder.to_path_buf(), id.to_owned()), written);
}

/// Writes `row` without reading the transcript, when nobody else has saved the conversation since this process remembered it.
/// `false`, with nothing changed, when that is not known to be so; [`replace`] then reads and merges.
pub(crate) async fn replace_remembered(folder: &Path, id: &str, row: &Row) -> Result<bool, String> {
  let key = (folder.to_path_buf(), id.to_owned());
  // Taken out while it is used: a write that fails leaves nothing that could be trusted.
  let Some(before) = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner).remove(&key) else { return Ok(false) };
  let mut connection = connect(folder).await?;
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate).await.map_err(failed)?;
  let saved = {
    let mut rows = transaction.query(SELECT_SAVED, (id,)).await.map_err(failed)?;
    let saved = rows.next().await.map_err(failed)?.map(|row| row.get::<i64>(0)).transpose().map_err(failed)?;
    while rows.next().await.map_err(failed)?.is_some() {}
    saved
  };
  if saved.map(i64::unsigned_abs) != Some(before.saved) {
    return Ok(false);
  }
  let changed = row.items.iter().enumerate().filter(|(position, body)| before.items.get(*position) != Some(&fingerprint(body)));
  for (position, body) in changed {
    transaction.execute(UPSERT_ITEM, (id, position as i64, body.as_str())).await.map_err(failed)?;
  }
  if before.items.len() > row.items.len() {
    transaction.execute(TRIM_ITEMS, (id, row.items.len() as i64)).await.map_err(failed)?;
  }
  transaction.execute(UPSERT_CONVERSATION, (id, row.version as i64, row.saved as i64, row.header.as_str())).await.map_err(failed)?;
  transaction.commit().await.map_err(failed)?;
  remember(folder, id, row);
  Ok(true)
}

/// Deletes the rows of one conversation in a single step.
pub(crate) async fn delete(folder: &Path, id: &str) -> Result<(), String> {
  let mut connection = connect(folder).await?;
  let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate).await.map_err(failed)?;
  transaction.execute(TRIM_ITEMS, (id, 0_i64)).await.map_err(failed)?;
  transaction.execute(DELETE_CONVERSATION, (id,)).await.map_err(failed)?;
  transaction.execute(DELETE_DIGEST, (id,)).await.map_err(failed)?;
  transaction.execute(DELETE_FILE, (id,)).await.map_err(failed)?;
  transaction.commit().await.map_err(failed)
}
