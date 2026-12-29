//! A save that another app made and that cannot be read at once is not lost: the observer asks for it again. It is a test program of
//! its own because reading counts rows, which the observer's other test watches.

use futures::executor::block_on;
use std::path::Path;
use ws_conversation::{save, Conversation, Observer};

/// Runs one statement on the database, as something other than this build might.
fn change(folder: &Path, statement: &str) {
  block_on(async {
    let path = folder.join("conversations.db");
    let database = turso::Builder::new_local(path.to_str().unwrap()).experimental_multiprocess_wal(true).build().await.unwrap();
    database.connect().unwrap().execute(statement, ()).await.unwrap();
  });
}

#[test]
fn a_save_that_cannot_be_read_is_asked_for_again() {
  let folder = tempfile::tempdir().unwrap();
  let mut observer = Observer::new(folder.path());
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Hello");
  save(folder.path(), &conversation).unwrap();
  // A format from the future stands for any reason a row cannot be read.
  change(folder.path(), "UPDATE conversations SET version = 99");
  let changes = observer.look();
  assert!(changes.changed.is_empty() && changes.removed.is_empty());

  change(folder.path(), "UPDATE conversations SET version = 1");
  assert_eq!(observer.look().changed.iter().map(|found| &found.id).collect::<Vec<_>>(), [&conversation.id]);
}
