//! Keeps the answers already paid for, so that asking the same thing again costs nothing.

use std::{
  collections::{hash_map::DefaultHasher, VecDeque},
  hash::{Hash, Hasher},
  sync::{Mutex, MutexGuard},
};

/// How many answers are kept; the oldest makes room for the next.
const KEPT: usize = 32;

/// The answers of models, in memory only. An answer is found again only for the same writer, rules, diff and request.
#[derive(Default)]
pub struct Drafts {
  answers: Mutex<VecDeque<(u64, String)>>,
}

impl Drafts {
  /// An empty store; `const`, so that the app can keep one for all windows.
  pub const fn new() -> Self {
    Self { answers: Mutex::new(VecDeque::new()) }
  }

  /// Forgets every answer, for a user who wants a new message for the same changes.
  pub fn clear(&self) {
    self.answers().clear();
  }

  /// What everything that shaped an answer comes to.
  pub(crate) fn key(parts: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
  }

  /// The answer kept for `key`.
  pub(crate) fn get(&self, key: u64) -> Option<String> {
    self.answers().iter().find(|(kept, _)| *kept == key).map(|(_, answer)| answer.clone())
  }

  /// Keeps `answer` for `key`.
  pub(crate) fn put(&self, key: u64, answer: String) {
    let mut answers = self.answers();
    if answers.len() == KEPT {
      answers.pop_front();
    }
    answers.push_back((key, answer));
  }

  /// The list, which stays usable after a panic elsewhere since every change to it is a single step.
  fn answers(&self) -> MutexGuard<'_, VecDeque<(u64, String)>> {
    self.answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
  }
}
