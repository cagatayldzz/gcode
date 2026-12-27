//! Keeps a used up limit from raising a system notification again and again.

use std::{collections::HashMap, hash::Hash};

/// How long an account stays quiet when its limit did not say when it starts over: the length of the shortest window.
const UNKNOWN_RESET: u64 = 5 * 60 * 60;

/// The accounts the user was already told about, each with the time in seconds until which it stays quiet.
#[derive(Debug)]
pub struct LimitQuiet<K>(HashMap<K, u64>);

// Written out, as deriving it would ask the key for a default too.
impl<K> Default for LimitQuiet<K> {
  /// Nobody has been told about anything yet.
  fn default() -> Self {
    Self(HashMap::new())
  }
}

// Deciding whether an account may be announced.
impl<K: Eq + Hash> LimitQuiet<K> {
  /// Whether `key` should be announced at `now`, and if so keeps it quiet until `resets_at`, when the limit starts over.
  pub fn announce(&mut self, key: K, resets_at: Option<u64>, now: u64) -> bool {
    if self.0.get(&key).is_some_and(|until| now < *until) {
      return false;
    }
    // A time that is missing or already past says nothing about the limit that was just hit.
    let until = resets_at.filter(|at| *at > now).unwrap_or(now + UNKNOWN_RESET);
    self.0.insert(key, until);
    true
  }
}
