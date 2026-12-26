//! What of the inbox the user has seen (`inbox.json` in the profile's folder): the items of the connected repositories are unread
//! until they are opened or marked, and again once the service says they changed.

use crate::write_json;
use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, BTreeSet},
  io,
  path::Path,
};

/// The read marks of one profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxRead {
  /// The repositories that were listed once. What one of them held then was taken as read, so that connecting it does not mark
  /// everything in it.
  pub repositories: BTreeSet<String>,
  /// When each item was last changed as the user saw it, by the item's key.
  pub seen: BTreeMap<String, String>,
}

// Its file, and what is unread.
impl InboxRead {
  /// Reads the marks; a missing or damaged file gives none.
  pub fn load(path: &Path) -> Self {
    let Some(root) = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else { return Self::default() };
    let repositories = root["repositories"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect();
    let seen = root["seen"].as_object().into_iter().flatten().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect();
    Self { repositories, seen }
  }

  /// Writes the marks.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    write_json(path, &json!({"repositories": self.repositories, "seen": self.seen}))
  }

  /// Whether the item changed since the user saw it, or was never seen.
  pub fn unread(&self, key: &str, updated: &str) -> bool {
    self.seen.get(key).is_none_or(|seen| seen != updated)
  }

  /// Notes that the item was seen as it is now. Says whether that changed anything.
  pub fn mark(&mut self, key: &str, updated: &str) -> bool {
    let changed = self.unread(key, updated);
    if changed {
      self.seen.insert(key.to_owned(), updated.to_owned());
    }
    changed
  }

  /// Takes in what a repository lists: the first time, all of it counts as read.
  pub fn meet<'a>(&mut self, repository: &str, items: impl Iterator<Item = (&'a str, &'a str)>) -> bool {
    if !self.repositories.insert(repository.to_owned()) {
      return false;
    }
    for (key, updated) in items {
      self.mark(key, updated);
    }
    true
  }
}
