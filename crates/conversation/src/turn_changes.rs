//! The files each turn changed, by writing tools and by commands alike, so that a turn can list them after the app restarts too.

use crate::{Conversation, Item};
use serde::{Deserialize, Serialize};
use std::{
  collections::HashMap,
  path::{Path, PathBuf},
};

/// What one file held before a turn and after it, as Git object ids, and how many lines that adds and removes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnFile {
  /// Relative to the repository.
  pub path: PathBuf,
  /// `None` for a file that was not there.
  pub before: Option<String>,
  /// `None` for a file that is gone.
  pub after: Option<String>,
  pub added: usize,
  pub removed: usize,
}

/// The changed files of one turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnChanges {
  /// The top folder of the repository the files are in.
  pub root: PathBuf,
  pub files: Vec<TurnFile>,
}

// Keeping the changes of each turn.
impl Conversation {
  /// What names the turn that runs, or ran last: the time of the message that began it. It stays the same when conversations are
  /// joined, unlike the message's position.
  pub fn current_turn(&self) -> Option<u64> {
    self.items.iter().rev().find_map(|item| match item {
      Item::User { at, .. } => Some(*at),
      _ => None,
    })
  }

  /// Adds the changes of one step to its turn and returns the files whose line counts are out of date. A file changed by several
  /// steps keeps what it held before the first one, and one that is back to that leaves the list.
  pub fn record_changes(&mut self, turn: u64, root: PathBuf, changes: Vec<TurnFile>) -> Vec<TurnFile> {
    let record = self.turn_changes.entry(turn).or_default();
    record.root = root;
    let mut stale = Vec::new();
    for change in changes {
      let at = record.files.iter().position(|file| file.path == change.path);
      let before = at.map_or_else(|| change.before.clone(), |at| record.files[at].before.clone());
      let merged = TurnFile { before, ..change };
      match at {
        Some(at) if merged.before == merged.after => {
          record.files.remove(at);
          continue;
        }
        Some(at) => record.files[at] = merged.clone(),
        None => record.files.push(merged.clone()),
      }
      stale.push(merged);
    }
    stale
  }

  /// Takes removed files out of the turns that list them, after the files came back as they were. Each is named relative to
  /// `root` with what it held. Returns the files that left a list.
  pub fn retract_removals(&mut self, root: &Path, removals: &[(PathBuf, String)]) -> Vec<PathBuf> {
    // Looked up by path, since a command can empty a folder of many files.
    let removals: HashMap<&Path, &str> = removals.iter().map(|(path, held)| (path.as_path(), held.as_str())).collect();
    let mut retracted = Vec::new();
    for record in self.turn_changes.values_mut().filter(|record| record.root == root) {
      record.files.retain(|file| {
        let passing = file.after.is_none() && file.before.as_deref().is_some_and(|held| removals.get(file.path.as_path()) == Some(&held));
        if passing {
          retracted.push(file.path.clone());
        }
        !passing
      });
    }
    retracted
  }

  /// Takes in the line counts of files of a turn. A count made for a version that was replaced meanwhile is dropped.
  pub fn set_line_counts(&mut self, turn: u64, counted: &[TurnFile]) {
    let Some(record) = self.turn_changes.get_mut(&turn) else { return };
    for count in counted {
      if let Some(file) = record.files.iter_mut().find(|file| file.path == count.path && file.after == count.after) {
        (file.added, file.removed) = (count.added, count.removed);
      }
    }
  }
}
