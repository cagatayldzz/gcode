//! Conversations are kept in a database. The files earlier versions wrote are taken into it and left where they are, those that
//! cannot be read are reported, and saving never loses what a newer build wrote.

use serde_json::{json, Value};
use std::{
  fs,
  path::{Path, PathBuf},
};
use ws_conversation::{load, load_all, load_reporting, remove, save, saved_text, saved_texts, Conversation, TRANSCRIPT_VERSION};

/// A conversation with one message.
fn greeting() -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Hello");
  conversation
}

/// The saved document of a conversation.
fn stored(folder: &Path, id: &str) -> Value {
  serde_json::from_str(&saved_text(folder, id).unwrap()).unwrap()
}

/// Writes the file an earlier version would have written for `conversation`, changed by `change`.
fn file(folder: &Path, conversation: &Conversation, change: impl FnOnce(&mut Value)) -> PathBuf {
  let mut document = serde_json::to_value(conversation).unwrap();
  change(&mut document);
  let path = folder.join(format!("{}.json", conversation.id));
  fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
  path
}

#[test]
fn a_saved_conversation_is_read_back_from_the_database() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = greeting();
  conversation.said("Again");
  save(folder.path(), &conversation).unwrap();
  assert!(folder.path().join("conversations.db").is_file());
  assert_eq!(load(folder.path(), &conversation.id).unwrap().items.len(), 2);
  // A shorter transcript leaves no entry of the longer one behind.
  conversation.items.truncate(1);
  save(folder.path(), &conversation).unwrap();
  assert_eq!(load(folder.path(), &conversation.id).unwrap().items.len(), 1);
  assert_eq!(saved_texts(folder.path()).unwrap().len(), 1);
}

#[test]
fn an_earlier_file_is_taken_in_and_left_as_it_is() {
  let folder = tempfile::tempdir().unwrap();
  let conversation = greeting();
  let path = file(folder.path(), &conversation, |_| {});
  let before = fs::read(&path).unwrap();
  assert_eq!(load_all(folder.path())[0].id, conversation.id);
  assert_eq!(fs::read(&path).unwrap(), before);
  // Deleting takes the file too, or the conversation would come back.
  remove(folder.path(), &conversation.id).unwrap();
  assert!(!path.exists());
  assert!(load_all(folder.path()).is_empty());
}

/// An earlier version running beside this one goes on writing its file.
#[test]
fn a_file_written_again_is_taken_in_again() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = greeting();
  file(folder.path(), &conversation, |_| {});
  assert_eq!(load_all(folder.path())[0].items.len(), 1);
  conversation.said("From the other app");
  file(folder.path(), &conversation, |_| {});
  assert_eq!(load(folder.path(), &conversation.id).unwrap().items.len(), 2);
}

#[test]
fn a_truncated_file_is_reported_and_left_as_it_is() {
  let folder = tempfile::tempdir().unwrap();
  let path = file(folder.path(), &greeting(), |_| {});
  let whole = fs::read(&path).unwrap();
  fs::write(&path, &whole[..whole.len() / 2]).unwrap();
  let (found, unreadable) = load_reporting(folder.path());
  assert!(found.is_empty());
  assert_eq!(unreadable.len(), 1);
  assert_eq!(unreadable[0].path, path);
  assert!(unreadable[0].reason.contains("damaged"), "{}", unreadable[0].reason);
  assert_eq!(fs::read(&path).unwrap(), whole[..whole.len() / 2]);
}

#[test]
fn unknown_fields_survive_a_save() {
  let folder = tempfile::tempdir().unwrap();
  let conversation = greeting();
  file(folder.path(), &conversation, |document| {
    document["from_later"] = json!({ "kept": true });
    document["items"][0]["from_later"] = json!(1);
  });
  let mut loaded = load_all(folder.path()).remove(0);
  loaded.said("Again");
  save(folder.path(), &loaded).unwrap();
  let after = stored(folder.path(), &conversation.id);
  assert_eq!(after["from_later"], json!({ "kept": true }));
  assert_eq!(after["items"][0]["from_later"], 1);
  assert_eq!(after["items"].as_array().unwrap().len(), 2);
}

#[test]
fn a_file_of_a_newer_format_is_reported_and_never_replaced() {
  let folder = tempfile::tempdir().unwrap();
  let path = file(folder.path(), &greeting(), |document| document["version"] = json!(TRANSCRIPT_VERSION + 1));
  let newer = fs::read(&path).unwrap();
  let (found, unreadable) = load_reporting(folder.path());
  assert!(found.is_empty());
  assert!(unreadable[0].reason.contains("newer version"));
  assert_eq!(fs::read(&path).unwrap(), newer);
}

/// A file from before versions is read, and the database gives it one.
#[test]
fn an_older_file_is_migrated() {
  let folder = tempfile::tempdir().unwrap();
  let conversation = greeting();
  file(folder.path(), &conversation, |document| {
    document["status"] = json!("merged");
    document["changed"] = json!(true);
  });
  let loaded = load_all(folder.path()).remove(0);
  assert!(!loaded.changed);
  save(folder.path(), &loaded).unwrap();
  let after = stored(folder.path(), &conversation.id);
  assert_eq!(after["version"], TRANSCRIPT_VERSION);
  assert!(after.get("status").is_none());
}

/// An answer nobody has read is still unread after a restart.
#[test]
fn the_unread_mark_is_saved() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = greeting();
  save(folder.path(), &conversation).unwrap();
  assert_eq!(stored(folder.path(), &conversation.id).get("unseen"), None);
  conversation.unseen = true;
  save(folder.path(), &conversation).unwrap();
  assert!(load_all(folder.path()).remove(0).unseen);
  // Reading it is saved too: the mark that was there before must not come back.
  conversation.unseen = false;
  save(folder.path(), &conversation).unwrap();
  assert!(!load_all(folder.path()).remove(0).unseen);
}

/// A field that is left out of the document while it is empty stays empty, rather than getting its earlier value back as though a
/// newer version had added it.
#[test]
fn an_emptied_field_stays_empty() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = greeting();
  conversation.past_sessions = vec!["earlier".to_string()];
  conversation.about.insert("tool".to_string(), "Lists the files".to_string());
  conversation.issue_check.seen = Some("abc".to_string());
  save(folder.path(), &conversation).unwrap();
  conversation.past_sessions.clear();
  conversation.about.clear();
  conversation.issue_check = Default::default();
  save(folder.path(), &conversation).unwrap();
  let after = stored(folder.path(), &conversation.id);
  for field in ["past_sessions", "about", "issue_check"] {
    assert_eq!(after.get(field), None, "{field}");
  }
}
