//! The text of the saved conversations, which the cleanup of attachments searches: all of it is handed over, also after the
//! database is opened anew, and a row that cannot be read leaves every attachment where it is.

use futures::executor::block_on;
use std::{fs, path::Path, time::Duration};
use ws_conversation::{save, visit_saved_texts, Conversation};

/// Saves a conversation that says `text`.
fn say(folder: &Path, text: &str) {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said(text);
  save(folder, &conversation).unwrap();
}

/// Every piece of the saved text, put together.
fn texts(folder: &Path) -> std::io::Result<String> {
  let mut all = String::new();
  visit_saved_texts(folder, &mut |text| all.push_str(text))?;
  Ok(all)
}

/// Runs one statement on the database, as something other than this build might.
fn change(folder: &Path, statement: &str) {
  block_on(async {
    let path = folder.join("conversations.db");
    let database = turso::Builder::new_local(path.to_str().unwrap()).experimental_multiprocess_wal(true).build().await.unwrap();
    database.connect().unwrap().execute(statement, ()).await.unwrap();
  });
}

#[test]
fn a_folder_without_conversations_is_not_made() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("conversations");
  assert_eq!(texts(&folder).unwrap(), "");
  assert!(!folder.exists());
}

#[test]
fn every_conversation_is_handed_over_also_by_a_database_made_anew() {
  let folder = tempfile::tempdir().unwrap();
  say(folder.path(), "first-shot.png");
  say(folder.path(), "second-shot.png");
  let all = texts(folder.path()).unwrap();
  assert!(all.contains("first-shot.png") && all.contains("second-shot.png"));
  // A database whose files were deleted under the app is opened anew.
  for entry in fs::read_dir(folder.path()).unwrap() {
    fs::remove_file(entry.unwrap().path()).unwrap();
  }
  say(folder.path(), "third-shot.png");
  let all = texts(folder.path()).unwrap();
  assert!(all.contains("third-shot.png") && !all.contains("first-shot.png"));
}

#[test]
fn attachments_stay_while_a_row_cannot_be_read() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("conversations");
  let attachments = data.path().join("attachments");
  fs::create_dir_all(&attachments).unwrap();
  let (named, unnamed) = (attachments.join("1-named.png"), attachments.join("2-unnamed.png"));
  fs::write(&named, "a").unwrap();
  fs::write(&unnamed, "b").unwrap();
  say(&folder, "Look at @1-named.png");
  let clean = || ws_storage::remove_old_attachments(data.path(), Duration::ZERO, |visit| visit_saved_texts(&folder, visit));
  // Bytes where text belongs.
  change(&folder, "INSERT INTO items (conversation, position, body) VALUES ('damaged', 0, x'00ff')");
  assert!(clean().is_err());
  assert!(named.exists() && unnamed.exists());
  change(&folder, "DELETE FROM items WHERE conversation = 'damaged'");
  assert_eq!(clean().unwrap(), 1);
  assert!(named.exists() && !unnamed.exists());
}
