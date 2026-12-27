//! The entries of a transcript, which remember how much of them is still as it was, so that whoever shows them looks only at the rest.

use crate::Item;
use serde::{Deserialize, Serialize};

/// The entries of a transcript, read as a slice. Every change goes through a method here, which notes where it began. It is saved
/// as the plain list of its entries.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Items {
  entries: Vec<Item>,
  /// How many entries from the start are unchanged since [`Items::take_unchanged`] was last asked. Zero for a new list, a loaded
  /// one and a copy, so that one which takes the place of another is read whole.
  #[serde(skip)]
  unchanged: usize,
}

// What changes the entries, each noting the first position it touched.
impl Items {
  /// Adds an entry at the end. The entries before it stay as they were.
  pub fn push(&mut self, item: Item) {
    self.entries.push(item);
  }

  /// Keeps the first `length` entries.
  pub fn truncate(&mut self, length: usize) {
    self.entries.truncate(length);
    self.unchanged = self.unchanged.min(length);
  }

  /// Takes all entries away.
  pub fn clear(&mut self) {
    self.truncate(0);
  }

  /// Takes the entries from `at` on out of the list and returns them.
  pub fn split_off(&mut self, at: usize) -> Vec<Item> {
    self.unchanged = self.unchanged.min(at);
    self.entries.split_off(at)
  }

  /// The entry at `at`, to change it where it stands.
  pub fn modify(&mut self, at: usize) -> Option<&mut Item> {
    let item = self.entries.get_mut(at)?;
    self.unchanged = self.unchanged.min(at);
    Some(item)
  }

  /// The entries as a plain list.
  pub fn into_vec(self) -> Vec<Item> {
    self.entries
  }

  /// How many entries from the start are as they were when this was last asked; from now on all of them count as seen. There is
  /// one reader of it, the list of messages on screen.
  pub fn take_unchanged(&mut self) -> usize {
    std::mem::replace(&mut self.unchanged, self.entries.len())
  }
}

// A copy has not been seen by anyone.
impl Clone for Items {
  fn clone(&self) -> Self {
    Self::from(self.entries.clone())
  }
}

// Two lists are the same when their entries are, whatever was seen of them.
impl PartialEq for Items {
  fn eq(&self, other: &Self) -> bool {
    self.entries == other.entries
  }
}

// Reading goes through the slice.
impl std::ops::Deref for Items {
  type Target = [Item];

  fn deref(&self) -> &[Item] {
    &self.entries
  }
}

// A list built elsewhere, which nobody has seen.
impl From<Vec<Item>> for Items {
  fn from(entries: Vec<Item>) -> Self {
    Self { entries, unchanged: 0 }
  }
}

// Loops over a borrowed list, as over a vector.
impl<'a> IntoIterator for &'a Items {
  type Item = &'a Item;
  type IntoIter = std::slice::Iter<'a, Item>;

  fn into_iter(self) -> Self::IntoIter {
    self.entries.iter()
  }
}
