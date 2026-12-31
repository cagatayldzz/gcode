//! The entries of a transcript, which remember how much of them is still as it was, so that whoever shows them looks only at the rest.
//!
//! A saved transcript is not read until something looks at its entries. Until then its [`Digest`] answers what lists ask of every
//! conversation, so that the history of those nobody opened stays on disk.

use crate::{
  solved_issues, store,
  transcript::{written_in, written_path},
  Item,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
  borrow::Cow,
  collections::BTreeSet,
  path::{Path, PathBuf},
  sync::{Arc, OnceLock},
};

/// What is known of a saved transcript without its entries: all that is asked of conversations nobody is reading.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Digest {
  /// How many entries there are.
  count: usize,
  /// The first message of the user, which names the conversation and the issue it was started from.
  opening: Option<Item>,
  /// The last entry, which says how the latest turn ended.
  closing: Option<Item>,
  /// The paths the writing tools named, as they named them.
  written: Vec<String>,
  /// The issues the replies name as solved.
  solved: BTreeSet<u64>,
}

// Making a digest of entries.
impl Digest {
  /// The digest of `entries`.
  pub(crate) fn of(entries: &[Item]) -> Self {
    Self {
      count: entries.len(),
      opening: opening_of(entries).first().cloned(),
      closing: entries.last().cloned(),
      // Without a folder the paths stay as the tools named them, to be joined to wherever the conversation works by then.
      written: written_in(entries, Path::new("")).into_iter().map(|path| path.to_string_lossy().into_owned()).collect(),
      solved: solved_issues(entries),
    }
  }
}

/// The first message of the user, as a slice of one entry or none.
fn opening_of(entries: &[Item]) -> &[Item] {
  let at = entries.iter().position(|item| matches!(item, Item::User { .. }));
  at.map_or(&[], |at| &entries[at..=at])
}

/// Where the entries of a transcript are saved, and what is known of them without reading them.
#[derive(Debug)]
struct Stored {
  folder: PathBuf,
  id: String,
  digest: Digest,
}

/// The entries of a transcript, read as a slice. Every change goes through a method here, which notes where it began. It is saved
/// as the plain list of its entries.
#[derive(Debug)]
pub struct Items {
  /// Empty until the entries are read, which the first look at them does.
  entries: OnceLock<Vec<Item>>,
  /// Set while the entries are exactly the saved ones, read or not. The first change lets go of it.
  stored: Option<Arc<Stored>>,
  /// A change was made although the saved entries could not be read, so what is here must never replace them.
  lost: bool,
  /// Set for entries read from the database, until the first change.
  on_disk: bool,
  /// Set by a change to an entry until a writer takes the entries; one that only shortened them shows in no length.
  changed: bool,
  /// How many entries from the start are unchanged since [`Items::take_unchanged`] was last asked. Zero for a new list, a loaded
  /// one and a copy, so that one which takes the place of another is read whole.
  unchanged: usize,
  /// The writer that last took these entries, and how many from the start are as it took them. None for a new list, a loaded one
  /// and a copy, which a writer therefore takes whole.
  saved: Option<(u64, usize)>,
}

// Knowing about the entries without reading them, reading them and letting go of them.
impl Items {
  /// A transcript saved in `folder` under `id`, of which only `digest` is in memory.
  pub(crate) fn stored(folder: &Path, id: &str, digest: Digest) -> Self {
    let stored = Stored { folder: folder.to_path_buf(), id: id.to_owned(), digest };
    Self { stored: Some(Arc::new(stored)), entries: OnceLock::new(), ..Self::default() }
  }

  /// Whether the entries are in memory.
  pub fn is_loaded(&self) -> bool {
    self.entries.get().is_some()
  }

  /// How many entries there are.
  pub fn len(&self) -> usize {
    match (self.entries.get(), &self.stored) {
      (Some(entries), _) => entries.len(),
      (None, stored) => stored.as_ref().map_or(0, |stored| stored.digest.count),
    }
  }

  /// Whether there is no entry.
  pub fn is_empty(&self) -> bool {
    self.len() == 0
  }

  /// The last entry.
  pub fn last(&self) -> Option<&Item> {
    match (self.entries.get(), &self.stored) {
      (Some(entries), _) => entries.last(),
      (None, stored) => stored.as_ref().and_then(|stored| stored.digest.closing.as_ref()),
    }
  }

  /// The first message of the user, as a slice of one entry or none.
  pub fn opening(&self) -> &[Item] {
    match (self.entries.get(), &self.stored) {
      (Some(entries), _) => opening_of(entries),
      (None, stored) => stored.as_ref().map_or(&[], |stored| stored.digest.opening.as_slice()),
    }
  }

  /// Whether a writing tool named a path that `matches`. The status asks this on every frame, so nothing is collected.
  pub(crate) fn wrote(&self, matches: impl Fn(&str) -> bool) -> bool {
    match (self.entries.get(), &self.stored) {
      (None, Some(stored)) => stored.digest.written.iter().any(|path| matches(path)),
      _ => self.iter().filter_map(written_path).any(matches),
    }
  }

  /// The files the writing tools wrote, each once, from `folder`.
  pub(crate) fn written_in(&self, folder: &Path) -> Vec<PathBuf> {
    match (self.entries.get(), &self.stored) {
      (None, Some(stored)) => {
        let mut found: Vec<PathBuf> = Vec::new();
        for path in stored.digest.written.iter().map(|path| folder.join(path)) {
          if !found.contains(&path) {
            found.push(path);
          }
        }
        found
      }
      _ => written_in(self, folder),
    }
  }

  /// The issues the replies name as solved.
  pub fn solved(&self) -> BTreeSet<u64> {
    match (self.entries.get(), &self.stored) {
      (None, Some(stored)) => stored.digest.solved.clone(),
      _ => solved_issues(self),
    }
  }

  /// The entries, read for this one look when they are not in memory, so that going through many conversations keeps none.
  pub fn peek(&self) -> Cow<'_, [Item]> {
    match self.entries.get() {
      Some(entries) => Cow::Borrowed(entries),
      None => Cow::Owned(self.read().unwrap_or_default()),
    }
  }

  /// The digest to save while the entries have not been read, when they are those of `id` in `folder`: then only the rest of
  /// the conversation has to be written.
  pub(crate) fn unread(&self, folder: &Path, id: &str) -> Option<&Digest> {
    let stored = self.stored.as_ref().filter(|stored| stored.folder == folder && stored.id == id)?;
    (!self.is_loaded()).then_some(&stored.digest)
  }

  /// Whether a change was made to entries that could not be read.
  pub(crate) fn lost(&self) -> bool {
    self.lost
  }

  /// Lets go of the entries, which the next look reads again from `id` in `folder`. Only when they are known to be saved there:
  /// unchanged since they were read from it, or taken by `writer`, which the caller knows to have written all it took. `false`
  /// otherwise, so that nothing that is only in memory is dropped. Nothing is read from the disk.
  pub(crate) fn release(&mut self, folder: &Path, id: &str, writer: u64) -> bool {
    let Some(entries) = self.entries.get() else { return true };
    let taken = !self.changed && self.saved == Some((writer, entries.len()));
    if self.lost || !(self.stored.is_some() || self.on_disk || taken) {
      return false;
    }
    *self = Self::stored(folder, id, Digest::of(entries));
    true
  }

  /// Notes that these entries were just read from the database, as those another app saved are.
  pub(crate) fn mark_read(&mut self) {
    self.on_disk = true;
  }

  /// Roughly the memory the entries in memory hold.
  pub fn retained_bytes(&self) -> usize {
    let text = |item: &Item| match item {
      Item::User { text, .. } | Item::Reply { text, .. } | Item::Thought { text } | Item::Notice { text, .. } => text.len(),
      Item::Tool { id, name, summary, output, .. } => id.len() + name.len() + summary.len() + output.as_ref().map_or(0, String::len),
      Item::Worked { .. } => 0,
    };
    self.entries.get().map_or(0, |entries| entries.iter().map(|item| size_of::<Item>() + text(item)).sum())
  }

  /// The saved entries, read from the database.
  fn read(&self) -> Option<Vec<Item>> {
    let stored = self.stored.as_ref()?;
    store::read_items(&stored.folder, &stored.id).ok()
  }

  /// The entries for a change: they are read first, and from then on differ from the saved ones.
  fn own(&mut self) -> &mut Vec<Item> {
    if !self.is_loaded() {
      let read = self.read();
      self.lost |= read.is_none();
      self.entries = OnceLock::from(read.unwrap_or_default());
    }
    (self.stored, self.on_disk, self.changed) = (None, false, true);
    self.entries.get_mut().expect("the entries were just set")
  }
}

// What changes the entries, each noting the first position it touched.
impl Items {
  /// Adds an entry at the end. The entries before it stay as they were.
  pub fn push(&mut self, item: Item) {
    self.own().push(item);
  }

  /// Keeps the first `length` entries.
  pub fn truncate(&mut self, length: usize) {
    self.own().truncate(length);
    self.changed_from(length);
  }

  /// Takes all entries away.
  pub fn clear(&mut self) {
    self.truncate(0);
  }

  /// Takes the entries from `at` on out of the list and returns them.
  pub fn split_off(&mut self, at: usize) -> Vec<Item> {
    self.changed_from(at);
    self.own().split_off(at)
  }

  /// The entry at `at`, to change it where it stands.
  pub fn modify(&mut self, at: usize) -> Option<&mut Item> {
    if at >= self.len() {
      return None;
    }
    self.changed_from(at);
    self.own().get_mut(at)
  }

  /// Notes for both readers that the entries from `at` on are no longer as they saw them.
  fn changed_from(&mut self, at: usize) {
    self.unchanged = self.unchanged.min(at);
    if let Some((_, saved)) = &mut self.saved {
      *saved = (*saved).min(at);
    }
  }

  /// How many entries from the start are as `writer` last took them; from now on it has all of them. Another writer's mark says
  /// nothing about what this one has, so then the answer is none.
  pub(crate) fn take_saved(&mut self, writer: u64) -> usize {
    let length = self.len();
    let had = self.saved.replace((writer, length));
    self.changed = false;
    had.filter(|(by, _)| *by == writer).map_or(0, |(_, length)| length)
  }

  /// The entries as a plain list.
  pub fn into_vec(mut self) -> Vec<Item> {
    std::mem::take(self.own())
  }

  /// How many entries from the start are as they were when this was last asked; from now on all of them count as seen. There is
  /// one reader of it, the list of messages on screen.
  pub fn take_unchanged(&mut self) -> usize {
    let length = self.len();
    std::mem::replace(&mut self.unchanged, length)
  }
}

// An empty list, which is in memory.
impl Default for Items {
  fn default() -> Self {
    Self::from(Vec::new())
  }
}

// A copy has not been seen by anyone. One of unread entries stays unread, so copying it costs nothing.
impl Clone for Items {
  fn clone(&self) -> Self {
    let (entries, stored) = (self.entries.clone(), self.stored.clone());
    Self { entries, stored, lost: self.lost, on_disk: self.on_disk, changed: self.changed, unchanged: 0, saved: None }
  }
}

// Two lists are the same when their entries are, whatever was seen of them.
impl PartialEq for Items {
  fn eq(&self, other: &Self) -> bool {
    **self == **other
  }
}

// Reading goes through the slice, which reads the saved entries when they are not in memory.
impl std::ops::Deref for Items {
  type Target = [Item];

  fn deref(&self) -> &[Item] {
    if let Some(entries) = self.entries.get() {
      return entries;
    }
    match self.read() {
      Some(read) => self.entries.get_or_init(|| read),
      // Nothing is kept, so that the next look tries again.
      None => &[],
    }
  }
}

// A list built elsewhere, which nobody has seen.
impl From<Vec<Item>> for Items {
  fn from(entries: Vec<Item>) -> Self {
    Self { entries: OnceLock::from(entries), stored: None, lost: false, on_disk: false, changed: false, unchanged: 0, saved: None }
  }
}

// Saved as the plain list of the entries.
impl Serialize for Items {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    (**self).serialize(serializer)
  }
}

// Read from the plain list of the entries.
impl<'de> Deserialize<'de> for Items {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    Vec::deserialize(deserializer).map(Self::from)
  }
}

// Loops over a borrowed list, as over a vector.
impl<'a> IntoIterator for &'a Items {
  type Item = &'a Item;
  type IntoIter = std::slice::Iter<'a, Item>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
