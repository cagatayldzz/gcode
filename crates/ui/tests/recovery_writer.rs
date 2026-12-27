//! Checks that the recovery writer keeps the newest state of each draft while storage is slow or failing.

#[path = "../src/editor/recovery_writer.rs"]
mod recovery_writer;

use gpui_kit::base::input::Rope;
use recovery_writer::{DraftStore, RecoveryWriter, Snapshot};
use std::{
  io,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
  },
  thread,
};
use ws_storage::{Draft, RecoveryJournal};

/// Storage that records its writes, and can hold the first one open or fail.
#[derive(Default)]
struct TestStore {
  written: Mutex<Vec<(PathBuf, Option<String>)>>,
  /// Signals that the first write started, then waits to be released.
  gate: Mutex<Option<(mpsc::Sender<PathBuf>, mpsc::Receiver<()>)>>,
  failing: AtomicBool,
}

impl TestStore {
  /// Record one write after passing the gate.
  fn write(&self, path: PathBuf, text: Option<String>) -> io::Result<()> {
    if let Some((started, release)) = self.gate.lock().unwrap().take() {
      started.send(path.clone()).unwrap();
      release.recv().unwrap();
    }
    if self.failing.load(Ordering::SeqCst) {
      return Err(io::Error::other("storage failed"));
    }
    self.written.lock().unwrap().push((path, text));
    Ok(())
  }
}

impl DraftStore for TestStore {
  /// Record the stored text.
  fn store(&self, draft: &Draft) -> io::Result<()> {
    self.write(draft.path(), Some(draft.text.clone()))
  }

  /// Record the removal.
  fn remove(&self, path: &Path) -> io::Result<()> {
    self.write(path.to_path_buf(), None)
  }
}

/// Build a queue entry that holds this text.
fn edit(path: &str, text: &str) -> (PathBuf, Option<Snapshot>) {
  (path.into(), Some(Snapshot { text: Rope::from_str(text), base: None }))
}

#[test]
fn only_the_newest_queued_revision_is_written() {
  let writer = RecoveryWriter::new(TestStore::default());
  writer.queue([edit("/a", "first")]);
  writer.queue([edit("/a", "second")]);
  writer.flush().unwrap();

  assert_eq!(*writer.journal.written.lock().unwrap(), [(PathBuf::from("/a"), Some("second".to_owned()))]);
  assert!(!writer.has_pending());
}

#[test]
fn a_draft_discarded_while_storage_is_busy_is_not_written_afterwards() {
  let (started, first) = mpsc::channel();
  let (release, held) = mpsc::channel();
  let store = TestStore { gate: Mutex::new(Some((started, held))), ..TestStore::default() };
  let writer = Arc::new(RecoveryWriter::new(store));
  writer.queue([edit("/a", "a"), edit("/b", "b")]);
  let background = thread::spawn({
    let writer = writer.clone();
    move || writer.flush()
  });
  // Whichever file the batch writes second is discarded while the first is still being written.
  let other = PathBuf::from(if first.recv().unwrap() == Path::new("/a") { "/b" } else { "/a" });
  writer.queue([(other.clone(), None)]);
  release.send(()).unwrap();
  background.join().unwrap().unwrap();
  writer.flush().unwrap();

  let written = writer.journal.written.lock().unwrap();
  assert_eq!(written.iter().filter(|(path, _)| path == &other).collect::<Vec<_>>(), [&(other.clone(), None)]);
  assert_eq!(written.len(), 2);
}

#[test]
fn a_failed_write_is_retried_unless_a_newer_revision_replaced_it() {
  let writer = RecoveryWriter::new(TestStore::default());
  writer.journal.failing.store(true, Ordering::SeqCst);
  writer.queue([edit("/a", "old"), edit("/b", "kept")]);
  assert!(writer.flush().is_err());
  writer.queue([edit("/a", "new")]);
  writer.journal.failing.store(false, Ordering::SeqCst);
  writer.flush().unwrap();

  let mut written = writer.journal.written.lock().unwrap().clone();
  written.sort();
  assert_eq!(written, [(PathBuf::from("/a"), Some("new".to_owned())), (PathBuf::from("/b"), Some("kept".to_owned()))]);
}

#[test]
fn several_large_drafts_are_recovered_as_they_were_when_queued() {
  let dir = tempfile::tempdir().unwrap();
  let writer = RecoveryWriter::new(RecoveryJournal::new(dir.path()));
  let texts: Vec<_> = (0..3).map(|file| format!("file {file} \"quoted\"\n").repeat(100_000)).collect();
  writer.queue(texts.iter().enumerate().map(|(file, text)| {
    let mut live = Rope::from_str(text);
    let entry = (dir.path().join(format!("{file}.txt")), Some(Snapshot { text: live.clone(), base: None }));
    // Typing after the snapshot was taken must not change what it holds.
    live.insert(0, "later edit");
    entry
  }));
  writer.flush().unwrap();

  let (drafts, unreadable) = RecoveryJournal::new(dir.path()).load().unwrap();
  assert_eq!(unreadable, 0);
  assert_eq!(drafts.iter().map(|draft| draft.text.as_str()).collect::<Vec<_>>(), texts);
}
