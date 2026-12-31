//! Keeps the settings of copies of the app that run at the same time (a release and a development build) in step. Each copy holds
//! the settings in memory, so a plain save would undo whatever another one changed. Instead, what this copy changed since it last
//! saw the file is merged with what the file holds now.

use std::{
  io,
  path::{Path, PathBuf},
  time::SystemTime,
};

use serde_json::{Map, Value};

use crate::Preferences;

/// When a file was last written and how long it is, which says without reading it whether it may have changed.
type Stamp = Option<(SystemTime, u64)>;

/// The stamp of the file at `path`, if there is one.
fn stamp(path: &Path) -> Stamp {
  let metadata = std::fs::metadata(path).ok()?;
  Some((metadata.modified().ok()?, metadata.len()))
}

/// The settings file of one profile as this copy of the app last saw it.
pub struct PreferencesFile {
  /// Where the settings are saved.
  path: PathBuf,
  /// What the file held then. A setting that differs from this was changed by this copy.
  seen: Preferences,
  /// The stamp the file had then.
  stamp: Stamp,
}

impl PreferencesFile {
  /// Reads the settings at `path` and remembers what was there.
  pub fn open(path: PathBuf) -> (Self, Preferences) {
    // Taken before the read, so that a write during the read is found the next time.
    let stamp = stamp(&path);
    let preferences = Preferences::load(&path);
    (Self { path, seen: preferences.clone(), stamp }, preferences)
  }

  /// Takes into `preferences` what another copy has written since the file was last seen. Returns whether they changed.
  pub fn refresh(&mut self, preferences: &mut Preferences) -> bool {
    let now = stamp(&self.path);
    if now == self.stamp {
      return false;
    }
    self.stamp = now;
    // A missing or unreadable file says nothing: merging with the defaults would reset the settings.
    let Some(disk) = Preferences::read(&self.path) else { return false };
    let merged = Preferences::from_document(&object(merge(&self.seen.document(), &preferences.document(), &disk.document())));
    self.seen = disk;
    let changed = merged != *preferences;
    *preferences = merged;
    changed
  }

  /// Saves `preferences`, keeping what another copy changed in the meantime. Nothing is written when the file already holds them,
  /// so that two copies do not keep answering each other's writes.
  pub fn save(&mut self, preferences: &mut Preferences) -> io::Result<()> {
    // The stamp is not trusted here: two writes can fall within the same tick of the file system's clock.
    self.stamp = None;
    self.refresh(preferences);
    if self.stamp.is_some() && *preferences == self.seen {
      return Ok(());
    }
    preferences.save(&self.path)?;
    self.seen = preferences.clone();
    self.stamp = stamp(&self.path);
    Ok(())
  }
}

/// The object a merge of two documents gives.
fn object(value: Value) -> Map<String, Value> {
  match value {
    Value::Object(object) => object,
    _ => Map::new(),
  }
}

/// Three-way merge: what `ours` changed from `base` wins, and everything else is taken from `theirs`.
fn merge(base: &Value, ours: &Value, theirs: &Value) -> Value {
  match (ours, theirs) {
    // Objects are merged key by key, so that changes of different settings both stay.
    (Value::Object(ours), Value::Object(theirs)) => {
      let mut merged = Map::new();
      for key in ours.keys().chain(theirs.keys().filter(|key| !ours.contains_key(*key))) {
        if let Some(value) = merge_entry(base.get(key), ours.get(key), theirs.get(key)) {
          merged.insert(key.clone(), value);
        }
      }
      Value::Object(merged)
    }
    // Lists of things with an id, such as automations and accounts, are merged thing by thing.
    (Value::Array(our_items), Value::Array(their_items)) if identified(our_items) && identified(their_items) => {
      let base_items = base.as_array().map(Vec::as_slice).unwrap_or_default();
      let find = |items: &'_ [Value], id: &Value| items.iter().find(|item| item.get("id") == Some(id)).cloned();
      // The file's order leads, so that both copies end up with the same list and do not keep rewriting each other's.
      let added = our_items.iter().filter(|item| find(their_items, &item["id"]).is_none());
      let merged = their_items.iter().chain(added).filter_map(|item| {
        let id = &item["id"];
        merge_entry(find(base_items, id).as_ref(), find(our_items, id).as_ref(), find(their_items, id).as_ref())
      });
      Value::Array(merged.collect())
    }
    _ if ours == base => theirs.clone(),
    _ => ours.clone(),
  }
}

/// Merges one key or listed thing, which either side may have added or removed.
fn merge_entry(base: Option<&Value>, ours: Option<&Value>, theirs: Option<&Value>) -> Option<Value> {
  match (ours, theirs) {
    (Some(ours), Some(theirs)) => Some(merge(base.unwrap_or(&Value::Null), ours, theirs)),
    // On one side only: it was removed by the other if it is as it was, and otherwise it was added or changed here.
    (one, other) => {
      let kept = one.or(other)?;
      (base != Some(kept)).then(|| kept.clone())
    }
  }
}

/// Whether every item of a list is an object with an id.
fn identified(items: &[Value]) -> bool {
  items.iter().all(|item| item.get("id").is_some())
}
