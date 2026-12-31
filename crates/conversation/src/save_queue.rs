//! The writes of one conversation. Whoever changes it only hands over what changed, which never waits for the disk; the writes
//! happen wherever [`SaveQueue::drain`] is run. Changes that come faster than they are written are merged, so that at most one
//! waits.

use crate::{items::Digest, store, Conversation, Item};
use std::{
  cell::RefCell,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, MutexGuard, PoisonError,
  },
};

/// Tells the queues apart, so that entries know which of them has them.
static QUEUES: AtomicU64 = AtomicU64::new(1);

/// What a test runs at the start of a write.
type Pause = Box<dyn FnOnce()>;

// The pause of each thread, so that tests running side by side do not take each other's.
thread_local! {
  static BEFORE_WRITE: RefCell<Option<Pause>> = const { RefCell::new(None) };
}

/// Runs `pause` once, in the next queued write of this thread, while it is under way. It is there for tests, which have no other
/// way to make a disk slow.
pub fn before_write(pause: impl FnOnce() + 'static) {
  BEFORE_WRITE.set(Some(Box::new(pause)));
}

/// What changed in a conversation since it was last handed over.
struct Change {
  folder: PathBuf,
  /// The conversation without its entries.
  fields: Box<Conversation>,
  /// The position of the first entry of `entries`; those before it stay as they were.
  from: usize,
  /// Every entry from `from` on.
  entries: Vec<Item>,
  /// Set when the entries were never read, so only the fields are written; `from` and `entries` then say nothing.
  unread: Option<Digest>,
  /// The entries could not be read when they were changed, so nothing of this may be written.
  lost: bool,
}

/// What the changing side and the writing side share. It is only held for moments, never during a write.
#[derive(Default)]
struct Waiting {
  change: Option<Change>,
  /// A drain was asked for and has not ended.
  draining: bool,
  writing: bool,
  /// The last write failed, so what it held is still only here.
  failed: bool,
  /// The conversation was deleted: nothing may bring it back.
  deleted: bool,
}

/// The conversation as the writer has it. Holding it is holding the right to write.
#[derive(Default)]
struct Held {
  folder: PathBuf,
  fields: Conversation,
  /// The entries as they are stored, so that an unchanged one is not turned into JSON again.
  entries: Vec<String>,
  /// Of the latest change, as in [`Change`].
  unread: Option<Digest>,
  lost: bool,
}

/// The two halves of a queue, each behind its own lock.
#[derive(Default)]
struct Shared {
  waiting: Mutex<Waiting>,
  held: Mutex<Held>,
}

/// The writes of one conversation, in order. Clones are the same queue.
#[derive(Clone)]
pub struct SaveQueue {
  writer: u64,
  shared: Arc<Shared>,
}

// Each new queue has a number of its own.
impl Default for SaveQueue {
  fn default() -> Self {
    Self { writer: QUEUES.fetch_add(1, Ordering::Relaxed), shared: Arc::default() }
  }
}

/// Takes a lock, also after a thread that held it panicked: what it guards is replaced whole by the next change.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// Handing over changes, and writing them.
impl SaveQueue {
  /// Takes what changed in `conversation`, to be written to the database of `folder`. It copies the fields and the changed
  /// entries only, and does not wait for a write. `true` asks the caller to run [`Self::drain`] away from where it must not wait;
  /// `false` says that a drain asked for earlier takes this along.
  pub fn push(&self, folder: &Path, conversation: &mut Conversation) -> bool {
    // Entries nobody read are on disk as they are; taking them here would read them all for a change of a field.
    let unread = conversation.items.unread(folder, &conversation.id).cloned();
    let from = if unread.is_some() { 0 } else { conversation.items.take_saved(self.writer) };
    let entries = if unread.is_some() { Vec::new() } else { conversation.items[from..].to_vec() };
    let lost = conversation.items.lost();
    // What is copied apart, or never saved, is set aside while the rest is copied.
    let items = std::mem::take(&mut conversation.items);
    let writing = std::mem::take(&mut conversation.writing);
    let pondering = std::mem::take(&mut conversation.pondering);
    let fields = Box::new(conversation.clone());
    (conversation.items, conversation.writing, conversation.pondering) = (items, writing, pondering);
    let mut change = Change { folder: folder.to_path_buf(), fields, from, entries, unread, lost };
    let mut waiting = lock(&self.shared.waiting);
    // A change that still waits is merged: its entries before the new ones are still the latest.
    if let Some(mut earlier) = waiting.change.take().filter(|earlier| earlier.from < change.from) {
      earlier.entries.truncate(change.from - earlier.from);
      earlier.entries.append(&mut change.entries);
      (change.from, change.entries) = (earlier.from, earlier.entries);
    }
    waiting.change = Some(change);
    !std::mem::replace(&mut waiting.draining, true)
  }

  /// Writes until nothing waits, and says how often it wrote. It stops at the first failure; the next change tries again.
  pub fn drain(&self) -> Result<usize, String> {
    let mut writes = 0;
    loop {
      let result = self.flush();
      let mut waiting = lock(&self.shared.waiting);
      match result {
        Ok(wrote) => writes += usize::from(wrote),
        Err(error) => {
          waiting.draining = false;
          return Err(error);
        }
      }
      if waiting.change.is_none() {
        waiting.draining = false;
        return Ok(writes);
      }
    }
  }

  /// Writes on this thread what still waits, after a write that is under way: when it returns, everything handed over is on disk,
  /// or the error says why not. `true` when it had to write. For what must not go on before that, such as quitting.
  pub fn flush(&self) -> Result<bool, String> {
    let mut held = lock(&self.shared.held);
    let (change, write) = {
      let mut waiting = lock(&self.shared.waiting);
      let change = waiting.change.take();
      let write = !waiting.deleted && (change.is_some() || waiting.failed);
      waiting.writing = write;
      (change, write)
    };
    // Also for a deleted conversation, so that what is held stays in step with what was taken, should deleting it fail.
    let applied = change.map_or(Ok(()), |change| apply(&mut held, change));
    if !write {
      return applied.map(|()| false);
    }
    if let Some(pause) = BEFORE_WRITE.take() {
      pause();
    }
    let result = applied.and_then(|()| write_held(&mut held));
    let mut waiting = lock(&self.shared.waiting);
    (waiting.writing, waiting.failed) = (false, result.is_err());
    result.map(|()| true)
  }

  /// Lets go of the entries of `conversation`, which is saved in `folder`, so that they are read again when something next looks
  /// at them. `false` while anything of them may only be in memory: a write is waiting, under way or failed, or a change was
  /// never handed over. The caller drops this queue afterwards, since it holds a copy of every entry it wrote.
  pub fn release(&self, folder: &Path, conversation: &mut Conversation) -> bool {
    let waiting = lock(&self.shared.waiting);
    if waiting.writing || waiting.failed || waiting.change.is_some() {
      return false;
    }
    conversation.items.release(folder, &conversation.id, self.writer)
  }

  /// Whether something handed over has yet to be written.
  pub fn busy(&self) -> bool {
    let waiting = lock(&self.shared.waiting);
    waiting.writing || waiting.change.is_some()
  }

  /// Gives up a write that failed, because a newer copy of the conversation was taken from the disk.
  pub fn superseded(&self) {
    lock(&self.shared.waiting).failed = false;
  }

  /// Stops all writing of a deleted conversation, or allows it again when deleting failed. It does not wait for a write that is
  /// under way; [`Self::settle`] does.
  pub fn set_deleted(&self, deleted: bool) {
    lock(&self.shared.waiting).deleted = deleted;
  }

  /// Waits for a write that is under way, so that it cannot land after what the caller does next.
  pub fn settle(&self) {
    drop(lock(&self.shared.held));
  }
}

/// Brings what is held up to date with a change.
fn apply(held: &mut Held, change: Change) -> Result<(), String> {
  held.entries.truncate(change.from);
  (held.unread, held.lost) = (change.unread, change.lost);
  for item in &change.entries {
    // By way of a value, as a whole conversation is saved, so that both write an entry the same way.
    held.entries.push(serde_json::to_value(item).map_err(|error| error.to_string())?.to_string());
  }
  (held.folder, held.fields) = (change.folder, *change.fields);
  Ok(())
}

/// Writes what is held to the database.
fn write_held(held: &mut Held) -> Result<(), String> {
  if held.lost {
    return Err("The history could not be read, so it is not replaced.".into());
  }
  if let Some(digest) = &held.unread {
    return store::write_fields(&held.folder, &held.fields, digest);
  }
  let mut row = store::row_of(serde_json::to_value(&held.fields).map_err(|error| error.to_string())?)?;
  // Lent to the row for the write, so that they are not copied.
  row.items = std::mem::take(&mut held.entries);
  let result = store::put(&held.folder, &held.fields.id, &row, true);
  held.entries = row.items;
  result
}
