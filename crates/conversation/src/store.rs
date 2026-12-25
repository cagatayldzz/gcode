//! The transcript files: their format version, what happens to one that cannot be read, and saving without losing anything.

use crate::transcript::Conversation;
use serde::Serialize;
use serde_json::{Map, Value};
use std::{
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};
use ws_storage::{carry_unknown, Shape};

/// The format this build writes. A file without a version was written before there was one (version 0).
pub const TRANSCRIPT_VERSION: u64 = 1;

/// The key the format version is kept under.
const VERSION: &str = "version";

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
  ("assistant", Shape::Value),
  ("session", Shape::Value),
  ("model", Shape::Value),
  ("mode", Shape::Value),
  ("effort", Shape::Value),
  ("account", Shape::Value),
  ("reported_model", Shape::Value),
  ("context_used", Shape::Value),
  ("context_window", Shape::Value),
  ("items", Shape::Items(&["kind", "id", "at", "text"], &ITEM)),
  ("updated", Shape::Value),
  ("changed", Shape::Value),
  ("coded", Shape::Value),
  ("touched", Shape::Value),
  ("loose", Shape::Value),
  ("status", Shape::Value),
  ("branch", BRANCH),
  ("branch_name", Shape::Value),
  ("branch_named", Shape::Value),
  ("archived", Shape::Value),
  ("restored", Shape::Value),
  ("pinned", Shape::Value),
  ("withdrawn", Shape::Value),
  ("branch_renamed", Shape::Value),
  ("allowed_tools", Shape::Value),
  ("carried", Shape::Value),
]);

/// The format version a file claims.
fn version_of(document: &Map<String, Value>) -> u64 {
  document.get(VERSION).and_then(Value::as_u64).unwrap_or(0)
}

/// Reads one transcript, bringing an older format up to date in memory.
pub(crate) fn read(path: &Path) -> Result<Conversation, String> {
  let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be opened: {error}."))?;
  let document: Map<String, Value> = serde_json::from_slice(&bytes).map_err(|error| format!("The file is damaged: {error}."))?;
  // A newer format may mean other things by the same fields, so it is not guessed at.
  if version_of(&document) > TRANSCRIPT_VERSION {
    return Err("A newer version of the app wrote it.".into());
  }
  let older = version_of(&document) == 0;
  let mut conversation: Conversation = serde_json::from_value(Value::Object(document)).map_err(|error| format!("The file is damaged: {error}."))?;
  // Version 0 kept merged work marked as changed and told it by the status.
  if older && conversation.earlier_status.take().as_deref() == Some("merged") {
    conversation.settle();
  }
  Ok(conversation)
}

/// Writes a conversation to its file, keeping what a newer build added to it. A file of a newer format is never replaced, and a
/// damaged one is set aside first.
pub(crate) fn write(folder: &Path, conversation: &Conversation) -> Result<(), String> {
  let mut document = serde_json::to_value(conversation).map_err(|error| error.to_string())?;
  if let Value::Object(fields) = &mut document {
    fields.insert(VERSION.to_owned(), TRANSCRIPT_VERSION.into());
  }
  let target = folder.join(format!("{}.json", conversation.id));
  match std::fs::read(&target) {
    Ok(bytes) => match serde_json::from_slice::<Map<String, Value>>(&bytes) {
      Ok(existing) if version_of(&existing) > TRANSCRIPT_VERSION => {
        return Err("A newer version of the app wrote this conversation, so it is not replaced.".into());
      }
      Ok(existing) => carry_unknown(&mut document, &Value::Object(existing), &CONVERSATION),
      Err(_) => set_aside(&target)?,
    },
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
    Err(error) => return Err(error.to_string()),
  }
  write_file(folder, &conversation.id, &document)
}

/// Renames a damaged transcript. It keeps the extension, so that it goes on being reported as unreadable.
fn set_aside(path: &Path) -> Result<(), String> {
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let name = path.file_stem().unwrap_or_default().to_string_lossy();
  std::fs::rename(path, path.with_file_name(format!("{name}.damaged-{time}.json"))).map_err(|error| error.to_string())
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
