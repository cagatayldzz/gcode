//! What a conversation changed in the folder it shares with others and that is not on its branch yet, for the commit when a turn ends.

use std::path::Path;
use ws_git::Part;

/// The changes that wait, in the order they were made.
#[derive(Default)]
pub struct TurnParts {
  waiting: Vec<Part>,
}

// Changes leave only with a commit that took them, so a failed one loses nothing and newer ones go on waiting.
impl TurnParts {
  /// Takes in the changes of a step.
  pub fn add(&mut self, parts: Vec<Part>) {
    self.waiting.extend(parts);
  }

  /// Everything that waits, for a commit.
  pub fn pending(&self) -> Vec<Part> {
    self.waiting.clone()
  }

  /// These are committed. The same change made twice leaves once for each.
  pub fn committed(&mut self, parts: &[Part]) {
    for part in parts {
      if let Some(at) = self.waiting.iter().position(|waiting| waiting == part) {
        self.waiting.remove(at);
      }
    }
  }

  /// Takes out the waiting removals among `removals`, of files that came back, and returns those that waited here.
  pub fn retract(&mut self, removals: &[Part]) -> Vec<Part> {
    let mut taken = Vec::new();
    self.waiting.retain(|waiting| {
      // The mode is part of the comparison: a file that came back with another one did change.
      let passing = removals.contains(waiting);
      if passing {
        taken.push(waiting.clone());
      }
      !passing
    });
    taken
  }

  /// Whether a change of this file (absolute) waits.
  pub fn holds(&self, file: &Path) -> bool {
    self.waiting.iter().any(|part| file.ends_with(&part.file))
  }
}
