//! A read gives one revision of a conversation, its fields and its entries together, while another connection or another running
//! app saves or deletes it.

use std::{
  path::Path,
  process::Command,
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
  },
  thread,
  time::{Duration, Instant},
};
use ws_conversation::{between_reads, load, load_all, remove, save, saved_text, visit_saved_texts, Conversation};

/// How long a paused read waits for the writer. A writer that itself waits for the reader goes on once this has passed.
const PAUSE: Duration = Duration::from_secs(2);

/// How long anything may take before the test counts as stuck.
const LIMIT: Duration = Duration::from_secs(60);

/// The variable that hands the folder of the conversations to the writer in another process.
const WRITER_FOLDER: &str = "SNAPSHOT_WRITER_FOLDER";

/// Makes `conversation` the revision `mark`: the title and every one of its `entries` carry the mark.
fn mark(conversation: &mut Conversation, mark: &str, entries: usize) {
  conversation.title = mark.to_owned();
  conversation.items.clear();
  for _ in 0..entries {
    conversation.said(mark);
  }
}

/// A saved conversation in revision A, which has three entries.
fn saved_a(folder: &Path) -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  mark(&mut conversation, "A", 3);
  save(folder, &conversation).unwrap();
  conversation
}

/// The revision `conversation` is, checking that fields and entries belong to the same one.
fn revision(conversation: &Conversation) -> (String, usize) {
  let document = serde_json::to_value(conversation).unwrap();
  let items = document["items"].as_array().unwrap();
  assert!(items.iter().all(|item| item["text"] == conversation.title.as_str()), "mixed revisions: {document}");
  (conversation.title.clone(), items.len())
}

/// Runs `write` on another thread in the middle of the next read of this one. The answer tells when the write is done.
fn during_the_next_read(write: impl FnOnce() + Send + 'static) -> mpsc::Receiver<()> {
  let (done, finished) = mpsc::channel();
  let (release, released) = mpsc::channel();
  between_reads(move || {
    thread::spawn(move || {
      write();
      release.send(()).unwrap();
      done.send(()).unwrap();
    });
    // The read goes on either way: a writer may be waiting for it to end.
    let _ = released.recv_timeout(PAUSE);
  });
  finished
}

#[test]
fn a_read_keeps_one_revision_while_another_connection_saves() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = saved_a(folder.path());
  let id = conversation.id.clone();
  mark(&mut conversation, "B", 1);
  let path = folder.path().to_path_buf();
  let finished = during_the_next_read(move || save(&path, &conversation).unwrap());
  assert_eq!(revision(&load(folder.path(), &id).unwrap()), ("A".to_owned(), 3));
  finished.recv_timeout(LIMIT).unwrap();
  assert_eq!(revision(&load(folder.path(), &id).unwrap()), ("B".to_owned(), 1));
}

#[test]
fn reading_every_conversation_keeps_one_revision_of_each() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = saved_a(folder.path());
  mark(&mut conversation, "B", 1);
  let path = folder.path().to_path_buf();
  let finished = during_the_next_read(move || save(&path, &conversation).unwrap());
  let found = load_all(folder.path());
  assert_eq!(found.iter().map(revision).collect::<Vec<_>>(), [("A".to_owned(), 3)]);
  finished.recv_timeout(LIMIT).unwrap();
  assert_eq!(load_all(folder.path()).iter().map(revision).collect::<Vec<_>>(), [("B".to_owned(), 1)]);
}

#[test]
fn the_texts_of_the_conversations_keep_one_revision() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = saved_a(folder.path());
  let before = saved_text(folder.path(), &conversation.id).unwrap();
  mark(&mut conversation, "B", 1);
  let path = folder.path().to_path_buf();
  let finished = during_the_next_read(move || save(&path, &conversation).unwrap());
  let mut texts = String::new();
  visit_saved_texts(folder.path(), &mut |text| texts.push_str(text)).unwrap();
  finished.recv_timeout(LIMIT).unwrap();
  // The pause sits between the fields and the entries, which still come from the revision the fields were read in.
  assert_eq!(texts.matches("\"A\"").count(), before.matches("\"A\"").count());
  assert!(!texts.contains("\"B\""));
}

#[test]
fn a_read_is_whole_while_the_conversation_is_deleted() {
  let folder = tempfile::tempdir().unwrap();
  let id = saved_a(folder.path()).id;
  let (path, deleted) = (folder.path().to_path_buf(), id.clone());
  let finished = during_the_next_read(move || remove(&path, &deleted).unwrap());
  assert_eq!(revision(&load(folder.path(), &id).unwrap()), ("A".to_owned(), 3));
  finished.recv_timeout(LIMIT).unwrap();
  assert!(load(folder.path(), &id).is_none());
  assert!(load_all(folder.path()).is_empty());
}

/// The writer of the test below, which runs this binary again as a second app. Without the variable it does nothing.
#[test]
fn writer_in_another_process() {
  let Some(folder) = std::env::var_os(WRITER_FOLDER) else { return };
  let folder = Path::new(&folder);
  let mut conversation = load_all(folder).remove(0);
  mark(&mut conversation, "B", 1);
  save(folder, &conversation).unwrap();
}

#[test]
fn a_read_keeps_one_revision_while_another_app_saves() {
  let folder = tempfile::tempdir().unwrap();
  let id = saved_a(folder.path()).id;
  let path = folder.path().to_path_buf();
  let finished = during_the_next_read(move || {
    let mut writer =
      Command::new(std::env::current_exe().unwrap()).args(["--exact", "writer_in_another_process"]).env(WRITER_FOLDER, path).spawn().unwrap();
    let started = Instant::now();
    loop {
      if let Some(status) = writer.try_wait().unwrap() {
        assert!(status.success());
        return;
      }
      if started.elapsed() > LIMIT {
        writer.kill().unwrap();
        panic!("The writer did not finish.");
      }
      thread::sleep(Duration::from_millis(10));
    }
  });
  assert_eq!(revision(&load(folder.path(), &id).unwrap()), ("A".to_owned(), 3));
  finished.recv_timeout(LIMIT).unwrap();
  assert_eq!(revision(&load(folder.path(), &id).unwrap()), ("B".to_owned(), 1));
}

#[test]
fn reads_and_saves_under_contention_finish_and_stay_whole() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = saved_a(folder.path());
  let id = conversation.id.clone();
  let stop = Arc::new(AtomicBool::new(false));
  let (path, stopped) = (folder.path().to_path_buf(), stop.clone());
  let (done, finished) = mpsc::channel();
  let writer_done = done.clone();
  let writer = thread::spawn(move || {
    for round in 0.. {
      if stopped.load(Ordering::Relaxed) {
        break;
      }
      match round % 3 {
        0 => mark(&mut conversation, "B", 1),
        1 => mark(&mut conversation, "A", 3),
        _ => {
          remove(&path, &conversation.id).unwrap();
          continue;
        }
      }
      save(&path, &conversation).unwrap();
    }
    writer_done.send(()).unwrap();
  });
  let path = folder.path().to_path_buf();
  let reader = thread::spawn(move || {
    for _ in 0..200 {
      // A deleted conversation is missing, never partly there.
      for found in load(&path, &id).into_iter().chain(load_all(&path)) {
        let found = revision(&found);
        assert!(found == ("A".to_owned(), 3) || found == ("B".to_owned(), 1), "{found:?}");
      }
    }
    done.send(()).unwrap();
  });
  // The reader ends by itself, the writer once it is told to.
  let first = finished.recv_timeout(LIMIT);
  stop.store(true, Ordering::Relaxed);
  first.unwrap();
  finished.recv_timeout(LIMIT).unwrap();
  reader.join().unwrap();
  writer.join().unwrap();
}
