//! Transcripts that cannot be read are reported and kept, and saving never loses what a newer build wrote.

use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_conversation::{load_all, load_reporting, save, Conversation, TRANSCRIPT_VERSION};

/// The content of a transcript's file.
fn read(path: &Path) -> Value {
  serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// A saved conversation with one message, and the path of its file.
fn saved(folder: &Path) -> (Conversation, std::path::PathBuf) {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Hello");
  save(folder, &conversation).unwrap();
  let path = folder.join(format!("{}.json", conversation.id));
  (conversation, path)
}

#[test]
fn a_truncated_file_is_reported_and_left_as_it_is() {
  let folder = tempfile::tempdir().unwrap();
  let (_, path) = saved(folder.path());
  let whole = fs::read(&path).unwrap();
  fs::write(&path, &whole[..whole.len() / 2]).unwrap();
  let (found, unreadable) = load_reporting(folder.path());
  assert!(found.is_empty());
  assert_eq!(unreadable.len(), 1);
  assert_eq!(unreadable[0].path, path);
  assert!(unreadable[0].reason.contains("damaged"), "{}", unreadable[0].reason);
  assert_eq!(fs::read(&path).unwrap(), whole[..whole.len() / 2]);
}

/// Saving over a file that was damaged in the meantime keeps the damaged copy, which stays reported.
#[test]
fn a_damaged_file_is_set_aside_before_it_is_saved_over() {
  let folder = tempfile::tempdir().unwrap();
  let (conversation, path) = saved(folder.path());
  fs::write(&path, "{ torn").unwrap();
  save(folder.path(), &conversation).unwrap();
  let (found, unreadable) = load_reporting(folder.path());
  assert_eq!(found.len(), 1);
  assert_eq!(unreadable.len(), 1);
  assert_eq!(fs::read_to_string(&unreadable[0].path).unwrap(), "{ torn");
}

#[test]
fn unknown_fields_survive_a_save() {
  let folder = tempfile::tempdir().unwrap();
  let (_, path) = saved(folder.path());
  let mut document = read(&path);
  document["from_later"] = json!({ "kept": true });
  document["items"][0]["from_later"] = json!(1);
  fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
  let mut conversation = load_all(folder.path()).remove(0);
  conversation.said("Again");
  save(folder.path(), &conversation).unwrap();
  let after = read(&path);
  assert_eq!(after["from_later"], json!({ "kept": true }));
  assert_eq!(after["items"][0]["from_later"], 1);
  assert_eq!(after["items"].as_array().unwrap().len(), 2);
}

#[test]
fn a_newer_format_is_reported_and_never_replaced() {
  let folder = tempfile::tempdir().unwrap();
  let (conversation, path) = saved(folder.path());
  let mut document = read(&path);
  document["version"] = json!(TRANSCRIPT_VERSION + 1);
  let newer = serde_json::to_vec(&document).unwrap();
  fs::write(&path, &newer).unwrap();
  let (found, unreadable) = load_reporting(folder.path());
  assert!(found.is_empty());
  assert!(unreadable[0].reason.contains("newer version"));
  assert!(save(folder.path(), &conversation).is_err());
  assert_eq!(fs::read(&path).unwrap(), newer);
}

/// A file from before versions is read, and the next save gives it one.
#[test]
fn an_older_file_is_migrated() {
  let folder = tempfile::tempdir().unwrap();
  let (_, path) = saved(folder.path());
  let mut document = read(&path);
  document.as_object_mut().unwrap().remove("version");
  document["status"] = json!("merged");
  document["changed"] = json!(true);
  fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
  let conversation = load_all(folder.path()).remove(0);
  assert!(!conversation.changed);
  save(folder.path(), &conversation).unwrap();
  assert_eq!(read(&path)["version"], TRANSCRIPT_VERSION);
  assert!(read(&path).get("status").is_none());
}

/// An answer nobody has read is still unread after a restart.
#[test]
fn the_unread_mark_is_saved() {
  let folder = tempfile::tempdir().unwrap();
  let (mut conversation, path) = saved(folder.path());
  assert_eq!(read(&path).get("unseen"), None);
  conversation.unseen = true;
  save(folder.path(), &conversation).unwrap();
  assert!(load_all(folder.path()).remove(0).unseen);
}
