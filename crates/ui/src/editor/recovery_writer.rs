//! Holds rope snapshots of unsaved buffers until a background flush encodes them into the recovery journal.

use gpui_kit::base::input::Rope;
use std::{
  collections::HashMap,
  io,
  path::{Path, PathBuf},
  sync::Mutex,
};
use ws_storage::{Draft, FileVersion, RecoveryJournal};

/// The storage a writer fills. Tests replace the journal to stand in for slow or failing storage.
pub(crate) trait DraftStore {
  /// Replace the stored draft of a file.
  fn store(&self, draft: &Draft) -> io::Result<()>;

  /// Delete the stored draft of a file.
  fn remove(&self, path: &Path) -> io::Result<()>;
}

// The application always writes to the profile's journal.
impl DraftStore for RecoveryJournal {
  /// Write the draft to its journal entry.
  fn store(&self, draft: &Draft) -> io::Result<()> {
    RecoveryJournal::store(self, draft)
  }

  /// Delete the journal entry of the file.
  fn remove(&self, path: &Path) -> io::Result<()> {
    RecoveryJournal::remove(self, path)
  }
}

/// Buffer contents at one moment. Cloning a rope shares its text, so taking a snapshot costs the same for any file size.
#[derive(Clone)]
pub(crate) struct Snapshot {
  pub(crate) text: Rope,
  pub(crate) base: Option<FileVersion>,
}

/// Serializes checkpoints and removals. The UI only locks the queue long enough to submit new work.
pub(crate) struct RecoveryWriter<S = RecoveryJournal> {
  pub(crate) journal: S,
  /// The newest unwritten state of each file; `None` removes its draft.
  pending: Mutex<HashMap<PathBuf, Option<Snapshot>>>,
  writing: Mutex<()>,
}

// Queueing is cheap enough for the interface thread; only `flush` encodes text and touches the disk.
impl<S: DraftStore> RecoveryWriter<S> {
  /// Create the writer that serializes updates to a profile's draft journal.
  pub(crate) fn new(journal: S) -> Self {
    Self { journal, pending: Mutex::default(), writing: Mutex::default() }
  }

  /// Queue new states, replacing any unwritten older state of the same files.
  pub(crate) fn queue(&self, batch: impl IntoIterator<Item = (PathBuf, Option<Snapshot>)>) {
    // Collect before locking so that a flush never waits for the caller's iterator.
    let batch: Vec<_> = batch.into_iter().collect();
    self.pending.lock().unwrap().extend(batch);
  }

  /// Report whether anything still has to be written.
  pub(crate) fn has_pending(&self) -> bool {
    !self.pending.lock().unwrap().is_empty()
  }

  /// Write queued journal entries under the writer lock and retain failed entries for retry.
  pub(crate) fn flush(&self) -> io::Result<()> {
    let _writing = self.writing.lock().unwrap();
    let batch = std::mem::take(&mut *self.pending.lock().unwrap());
    let mut failure = None;
    for (path, snapshot) in batch {
      // A state queued while earlier files were being written makes this one obsolete. The newer one stays queued for the
      // next flush, so a draft that was saved or discarded meanwhile is not written again.
      if self.pending.lock().unwrap().contains_key(&path) {
        continue;
      }
      let result = match &snapshot {
        // The text is copied out of the rope here, away from the interface thread.
        Some(snapshot) => self.journal.store(&Draft::new(&path, snapshot.text.to_string(), snapshot.base.clone())),
        None => self.journal.remove(&path),
      };
      if let Err(error) = result {
        failure = Some(error);
        self.pending.lock().unwrap().entry(path).or_insert(snapshot);
      }
    }
    failure.map_or(Ok(()), Err)
  }
}
