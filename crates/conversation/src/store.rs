//! The saved conversations: their format version, what happens to one that cannot be read, and saving without losing anything.
//! They are rows of a database; the files earlier versions wrote, one for each conversation, are taken into it.

use crate::{
  database::{self, Row},
  items::{Digest, Items},
  transcript::Conversation,
  Item,
};
use futures::executor::block_on;
use serde::Serialize;
use serde_json::{Map, Value};
use std::{
  collections::HashMap,
  io,
  path::{Path, PathBuf},
  time::UNIX_EPOCH,
};
use ws_storage::{carry_unknown, Shape};

/// The format this build writes. A file without a version was written before there was one (version 0).
pub const TRANSCRIPT_VERSION: u64 = 1;

/// The key the format version is kept under.
const VERSION: &str = "version";

/// The key of the entries, which have a table of their own.
const ITEMS: &str = "items";

/// The key of the time of the latest activity.
const UPDATED: &str = "updated";

/// A saved conversation that cannot be read. Its file is left as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
  pub path: PathBuf,
  /// Why, in words for the user.
  pub reason: String,
}

// The branch a conversation keeps, as far as carrying unknown fields needs it.
const BRANCH: Shape = Shape::Fields(&[("name", Shape::Value), ("base", Shape::Value), ("merged", Shape::Value)]);

// The fields of every kind of entry.
const ITEM: Shape = Shape::Fields(&[
  ("kind", Shape::Value),
  ("text", Shape::Value),
  ("at", Shape::Value),
  ("id", Shape::Value),
  ("name", Shape::Value),
  ("summary", Shape::Value),
  ("output", Shape::Value),
  ("failed", Shape::Value),
  ("milliseconds", Shape::Value),
]);

// Every field a build writes or retired: one that is missing here would come back after being removed.
const CONVERSATION: Shape = Shape::Fields(&[
  (VERSION, Shape::Value),
  ("id", Shape::Value),
  ("project", Shape::Value),
  ("folder", Shape::Value),
  ("title", Shape::Value),
  ("automation", Shape::Value),
  ("assistant", Shape::Value),
  ("session", Shape::Value),
  ("past_sessions", Shape::Value),
  ("model", Shape::Value),
  ("mode", Shape::Value),
  ("effort", Shape::Value),
  ("account", Shape::Value),
  ("reported_model", Shape::Value),
  ("context_used", Shape::Value),
  ("context_window", Shape::Value),
  ("session_cost", Shape::Value),
  ("earlier_cost", Shape::Value),
  ("items", Shape::Items(&["kind", "id", "at", "text"], &ITEM)),
  ("checkpoints", Shape::Value),
  ("updated", Shape::Value),
  ("changed", Shape::Value),
  ("coded", Shape::Value),
  ("touched", Shape::Value),
  ("turn_changes", Shape::Value),
  ("loose", Shape::Value),
  ("issue_stage", Shape::Value),
  ("issue_sync", Shape::Value),
  ("delivered", Shape::Value),
  ("issue_check", Shape::Value),
  ("solved", Shape::Value),
  ("status", Shape::Value),
  ("branch", BRANCH),
  ("branch_name", Shape::Value),
  ("branch_named", Shape::Value),
  ("adopted_at", Shape::Value),
  ("handoff", Shape::Value),
  ("marked_done", Shape::Value),
  ("closed", Shape::Value),
  ("archived", Shape::Value),
  ("restored", Shape::Value),
  ("pinned", Shape::Value),
  ("compact", Shape::Value),
  ("discarded", Shape::Value),
  ("withdrawn", Shape::Value),
  ("branch_renamed", Shape::Value),
  ("allowed_tools", Shape::Value),
  ("carried", Shape::Value),
  ("additions", Shape::Value),
  ("given", Shape::Value),
  ("unsent", Shape::Value),
  ("about", Shape::Value),
  ("unseen", Shape::Value),
]);

/// The format version a file claims.
fn version_of(document: &Map<String, Value>) -> u64 {
  document.get(VERSION).and_then(Value::as_u64).unwrap_or(0)
}

/// Turns a saved document into a conversation, bringing an older format up to date in memory.
fn parse(document: Map<String, Value>) -> Result<Conversation, String> {
  // A newer format may mean other things by the same fields, so it is not guessed at.
  if version_of(&document) > TRANSCRIPT_VERSION {
    return Err("A newer version of the app wrote it.".into());
  }
  let older = version_of(&document) == 0;
  // Earlier builds could close a finished conversation. It opens as done; the field is dropped by the next save.
  let was_closed = document.get("closed").and_then(Value::as_bool) == Some(true);
  let mut conversation: Conversation = serde_json::from_value(Value::Object(document)).map_err(|error| format!("It is damaged: {error}."))?;
  // Version 0 kept merged work marked as changed and told it by the status.
  if older && conversation.earlier_status.take().as_deref() == Some("merged") {
    conversation.settle();
  }
  conversation.marked_done |= was_closed;
  Ok(conversation)
}

/// Puts the rows of a conversation together as one document.
fn document_of(row: &Row) -> Result<Map<String, Value>, String> {
  let damaged = |error: serde_json::Error| format!("It is damaged: {error}.");
  let mut document: Map<String, Value> = serde_json::from_str(&row.header).map_err(damaged)?;
  let items = row.items.iter().map(|item| serde_json::from_str(item)).collect::<Result<Vec<Value>, _>>().map_err(damaged)?;
  document.insert(ITEMS.to_owned(), items.into());
  document.insert(VERSION.to_owned(), row.version.into());
  Ok(document)
}

/// The file an earlier version keeps the conversation `id` in.
fn file_of(folder: &Path, id: &str) -> PathBuf {
  folder.join(format!("{id}.json"))
}

/// When a file was last written, in nanoseconds since 1970.
fn modified(path: &Path) -> Option<u64> {
  let time = std::fs::metadata(path).ok()?.modified().ok()?;
  u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_nanos()).ok()
}

/// Takes the file of one conversation into the database, when it is not the one taken in before: on the first start with a
/// database, and whenever an earlier version of the app, running beside this one, writes it. `known` is the time the file had when
/// it was last taken in; the clock is not asked, since file times lag behind it. The file stays where it is.
fn take_in(folder: &Path, path: &Path, known: Option<u64>) -> Result<(), String> {
  let Some(written) = modified(path).filter(|written| known != Some(*written)) else { return Ok(()) };
  let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be opened: {error}."))?;
  let document: Map<String, Value> = serde_json::from_slice(&bytes).map_err(|error| format!("The file is damaged: {error}."))?;
  // Only what can be read goes in, so that a damaged file goes on being reported.
  let conversation = parse(document.clone())?;
  // The file's name is the id it was saved under.
  let id = conversation.id.as_str();
  if path.file_stem().and_then(|stem| stem.to_str()) != Some(id) {
    return Err("Its id does not match the name of its file.".into());
  }
  let mut connection = block_on(database::connect(folder))?;
  // Rows with later work than the file are kept. A document without the time counts as never used.
  let updated = |document: &Map<String, Value>| document.get(UPDATED).and_then(Value::as_u64).unwrap_or(0);
  let newer = block_on(database::read_snapshot(&mut connection, id))?
    .and_then(|row| document_of(&row).ok())
    .is_some_and(|there| updated(&there) > updated(&document));
  if !newer {
    // What goes in is the conversation as this build writes it, so that an older format is not stored under the current number.
    let mut current = serde_json::to_value(&conversation).map_err(|error| error.to_string())?;
    let written = current.clone();
    carry_unknown(&mut current, &Value::Object(document), &CONVERSATION);
    let own = current == written;
    let Value::Object(current) = current else { return Err("The conversation is not an object.".into()) };
    put(folder, id, &row_of(Value::Object(current))?, own)?;
  }
  block_on(database::note_file(&connection, id, written))
}

/// The files taken in so far, with the time each had.
fn taken(folder: &Path) -> Result<HashMap<String, u64>, String> {
  block_on(async { database::files(&database::connect(folder).await?).await })
}

/// Brings the files of the folder into the database and returns those that cannot be read.
pub(crate) fn take_in_all(folder: &Path) -> Result<Vec<Unreadable>, String> {
  let entries = match std::fs::read_dir(folder) {
    Ok(entries) => entries,
    // A folder that is not there yet holds no conversations.
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(error) => return Err(format!("The folder cannot be read: {error}.")),
  };
  let known = taken(folder)?;
  let mut unreadable = Vec::new();
  for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
    if path.extension().is_none_or(|extension| extension != "json") {
      continue;
    }
    let before = path.file_stem().and_then(|stem| stem.to_str()).and_then(|id| known.get(id).copied());
    if let Err(reason) = take_in(folder, &path, before) {
      unreadable.push(Unreadable { path, reason });
    }
  }
  Ok(unreadable)
}

/// Which conversations the database holds, and when each was saved.
pub(crate) fn revisions(folder: &Path) -> Result<HashMap<String, u64>, String> {
  // Looking must not make a database where nothing was ever saved.
  if !folder.exists() {
    return Ok(HashMap::new());
  }
  block_on(async { database::revisions(&database::connect(folder).await?).await })
}

/// The document of one conversation, taken in from its file first when that is newer.
pub(crate) fn document(folder: &Path, id: &str) -> Result<Option<Map<String, Value>>, String> {
  if !folder.exists() {
    return Ok(None);
  }
  let file = file_of(folder, id);
  if file.exists() {
    // A file that cannot be read leaves the rows as they are.
    let _ = take_in(folder, &file, taken(folder)?.get(id).copied());
  }
  let row = block_on(async { database::read_snapshot(&mut database::connect(folder).await?, id).await })?;
  row.map(|row| document_of(&row)).transpose()
}

/// Reads one conversation.
pub(crate) fn read(folder: &Path, id: &str) -> Result<Option<Conversation>, String> {
  document(folder, id)?.map(parse).transpose()
}

/// The digest as it is saved.
fn digest_text(digest: &Digest) -> Result<String, String> {
  serde_json::to_string(digest).map_err(|error| error.to_string())
}

/// The entries of one saved conversation, without the rest of it.
pub(crate) fn read_items(folder: &Path, id: &str) -> Result<Vec<Item>, String> {
  // Looking must not make a database where nothing was ever saved.
  if !folder.join(database::FILE).exists() {
    return Err("The conversation is not saved.".into());
  }
  let row = block_on(async { database::read_snapshot(&mut database::connect(folder).await?, id).await })?;
  let row = row.ok_or("The conversation is not saved.")?;
  row.items.iter().map(|item| serde_json::from_str(item).map_err(|error| format!("It is damaged: {error}."))).collect()
}

/// One conversation as a list shows it: its entries stay on disk until something looks at them. One saved since its digest was
/// made is read whole once to make it anew.
fn listed(connection: &mut turso::Connection, folder: &Path, id: &str) -> Result<Option<Conversation>, String> {
  let Some((fields, digest)) = block_on(database::read_listing(connection, id))? else { return Ok(None) };
  if let Some(digest) = digest.and_then(|digest| serde_json::from_str::<Digest>(&digest).ok()) {
    let mut conversation = parse(document_of(&fields)?)?;
    conversation.items = Items::stored(folder, id, digest);
    return Ok(Some(conversation));
  }
  let Some(row) = block_on(database::read_snapshot(connection, id))? else { return Ok(None) };
  let mut conversation = parse(document_of(&row)?)?;
  let digest = Digest::of(&conversation.items);
  // A digest that cannot be written is made again at the next start.
  let _ = block_on(database::note_digest(connection, id, row.saved, &digest_text(&digest)?));
  conversation.items = Items::stored(folder, id, digest);
  Ok(Some(conversation))
}

/// Writes the fields of a conversation whose entries were never read, which therefore are saved already.
pub(crate) fn write_fields(folder: &Path, conversation: &Conversation, digest: &Digest) -> Result<(), String> {
  // The copy shares nothing with the entries, so that writing the fields does not read them.
  let mut fields = conversation.clone();
  fields.items = Items::default();
  let plain = row_of(serde_json::to_value(&fields).map_err(|error| error.to_string())?)?;
  block_on(database::replace_fields(folder, &conversation.id, &digest_text(digest)?, |existing| {
    if existing.version > TRANSCRIPT_VERSION {
      return Err("A newer version of the app wrote this conversation, so it is not replaced.".into());
    }
    let mut whole = Value::Object(document_of(&plain)?);
    carry_unknown(&mut whole, &Value::Object(document_of(existing)?), &CONVERSATION);
    row_of(whole)
  }))
}

/// One conversation with all of its entries, fields and entries of one revision.
fn whole(connection: &mut turso::Connection, id: &str) -> Result<Option<Conversation>, String> {
  block_on(database::read_snapshot(connection, id)).and_then(|row| row.map(|row| document_of(&row).and_then(parse)).transpose())
}

/// Every conversation of the database that can be read, and those that cannot. With `listing` their entries are left on disk
/// until something looks at them.
pub(crate) fn read_all(folder: &Path, listing: bool) -> Result<(Vec<Conversation>, Vec<Unreadable>), String> {
  let ids = revisions(folder)?;
  let (mut found, mut unreadable) = (Vec::new(), Vec::new());
  if ids.is_empty() {
    return Ok((found, unreadable));
  }
  let mut connection = block_on(database::connect(folder))?;
  // Each conversation is a snapshot of its own, so that a long list does not hold one open. One deleted since is left out.
  for id in ids.keys() {
    let read = if listing { listed(&mut connection, folder, id) } else { whole(&mut connection, id) };
    match read {
      Ok(conversation) => found.extend(conversation),
      Err(reason) => unreadable.push(Unreadable { path: folder.join(database::FILE), reason: format!("Conversation {id}: {reason}") }),
    }
  }
  Ok((found, unreadable))
}

/// The rows a document is saved as.
pub(crate) fn row_of(mut document: Value) -> Result<Row, String> {
  let Some(header) = document.as_object_mut() else { return Err("The conversation is not an object.".into()) };
  let items = match header.remove(ITEMS) {
    Some(Value::Array(items)) => items.iter().map(Value::to_string).collect(),
    _ => Vec::new(),
  };
  // The format has its own column.
  header.remove(VERSION);
  Ok(Row { version: TRANSCRIPT_VERSION, saved: database::now(), header: document.to_string(), items })
}

/// Writes `document` over the rows of the conversation `id`, keeping what a newer build added to them. Rows of a newer format, and
/// rows that cannot be read, are never replaced. `own` says that `document` holds only what this build writes, so that a later save
/// can produce all of it again; a file taken in may hold more.
pub(crate) fn put(folder: &Path, id: &str, plain: &Row, own: bool) -> Result<(), String> {
  // Rows that are still the ones written from here hold nothing to keep, so they are not read.
  if own && block_on(database::replace_remembered(folder, id, plain))? {
    return Ok(());
  }
  let mut merged = None;
  block_on(database::replace(folder, id, |existing| {
    let mut whole = Value::Object(document_of(plain)?);
    if let Some(existing) = existing {
      if existing.version > TRANSCRIPT_VERSION {
        return Err("A newer version of the app wrote this conversation, so it is not replaced.".into());
      }
      carry_unknown(&mut whole, &Value::Object(document_of(existing)?), &CONVERSATION);
    }
    let row = row_of(whole)?;
    // Only rows without fields of another build can be written again from the conversation alone.
    if own && row.header == plain.header && row.items == plain.items {
      merged = Some(Row { version: row.version, saved: row.saved, header: String::new(), items: row.items.clone() });
    }
    Ok(row)
  }))?;
  if let Some(written) = merged {
    database::remember(folder, id, &written);
  }
  Ok(())
}

/// Writes a conversation to the database.
pub(crate) fn write(folder: &Path, conversation: &Conversation) -> Result<(), String> {
  if conversation.items.lost() {
    return Err("The history could not be read, so it is not replaced.".into());
  }
  if let Some(digest) = conversation.items.unread(folder, &conversation.id) {
    return write_fields(folder, conversation, digest);
  }
  let document = serde_json::to_value(conversation).map_err(|error| error.to_string())?;
  put(folder, &conversation.id, &row_of(document)?, true)
}

/// Deletes a conversation: its rows and the file an earlier version wrote, which would otherwise bring it back.
pub(crate) fn delete(folder: &Path, id: &str) -> Result<(), String> {
  match std::fs::remove_file(file_of(folder, id)) {
    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.to_string()),
    _ => {}
  }
  if !folder.exists() {
    return Ok(());
  }
  block_on(database::delete(folder, id))
}

/// Hands the text of every saved conversation to `visit`, for looking up what they name. It comes in pieces, each the fields of a
/// conversation or one of its entries, so that the transcripts are never held all at once; no name is split over two pieces. A
/// conversation that cannot be read is an error, so that nothing is taken for unnamed.
pub fn visit_saved_texts(folder: &Path, visit: &mut dyn FnMut(&str)) -> io::Result<()> {
  // Looking must not make a database where nothing was ever saved.
  if !folder.exists() {
    return Ok(());
  }
  block_on(async { database::visit_texts(&mut database::connect(folder).await?, visit).await }).map_err(io::Error::other)
}

/// The saved conversation `id` as one JSON document.
pub fn saved_text(folder: &Path, id: &str) -> Option<String> {
  Some(Value::Object(document(folder, id).ok()??).to_string())
}

/// Writes `value` to the file named after `id`, readable by the user only: a temporary file of its own reaches the disk and then
/// takes the target's place, so that a file is never half written.
pub(crate) fn write_file(folder: &Path, id: &str, value: &impl Serialize) -> Result<(), String> {
  let write = || -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    ws_storage::write_private(&folder.join(format!("{id}.json")), &serde_json::to_vec(value)?)
  };
  write().map_err(|error| error.to_string())
}
