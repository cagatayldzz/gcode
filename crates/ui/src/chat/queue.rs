//! The messages that wait for the running turn, each under a name of its own. The phone edits and removes them by that name, so
//! that a change meant for one that has been sent meanwhile is turned away and never lands on its neighbor.

use super::*;
use crate::strings::tr;
use serde::Serialize;
use std::{
  sync::{
    atomic::{AtomicU64, Ordering},
    LazyLock,
  },
  time::{SystemTime, UNIX_EPOCH},
};

/// When this run began, so that a name kept by a phone from before a restart matches nothing afterwards.
static RUN: LazyLock<u128> = LazyLock::new(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos()));

/// How many names were given out in this run.
static NAMED: AtomicU64 = AtomicU64::new(0);

/// One waiting message.
#[derive(Clone, Serialize)]
pub(crate) struct Queued {
  pub id: String,
  pub text: String,
}

// Naming a message as it starts to wait.
impl Queued {
  /// The message under a new name.
  fn new(text: String) -> Self {
    Self { id: format!("q{:x}-{}", *RUN, NAMED.fetch_add(1, Ordering::Relaxed)), text }
  }
}

/// The waiting messages in the order they are sent. It reads and changes like a list of texts.
#[derive(Default)]
pub(crate) struct Queue(Vec<Queued>);

// What the conversation does with its queue.
impl Queue {
  /// Adds a message at the end.
  pub(crate) fn push(&mut self, text: String) {
    self.0.push(Queued::new(text));
  }

  /// Puts a message at `at`.
  pub(crate) fn insert(&mut self, at: usize, text: String) {
    self.0.insert(at, Queued::new(text));
  }

  /// Takes the message at `at` out.
  pub(crate) fn remove(&mut self, at: usize) -> String {
    self.0.remove(at).text
  }

  /// How many wait.
  pub(crate) fn len(&self) -> usize {
    self.0.len()
  }

  /// Whether nothing waits.
  pub(crate) fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  /// The texts in order.
  pub(crate) fn iter(&self) -> impl Iterator<Item = &String> {
    self.0.iter().map(|queued| &queued.text)
  }

  /// A copy of the texts, as a handed over turn and the phone's list keep them.
  pub(crate) fn texts(&self) -> Vec<String> {
    self.iter().cloned().collect()
  }

  /// The messages with their names.
  pub(crate) fn entries(&self) -> &[Queued] {
    &self.0
  }
}

// A queue taken over from another process of the app; its messages get names of this one.
impl From<Vec<String>> for Queue {
  fn from(texts: Vec<String>) -> Self {
    Self(texts.into_iter().map(Queued::new).collect())
  }
}

// The changes a phone makes to what waits.
impl Chat {
  /// Puts new words in place of a waiting message, which keeps its place and name.
  pub(crate) fn edit_queued(&mut self, id: &str, text: String, cx: &mut Context<Self>) -> Result<(), String> {
    let queued = self.later.0.iter_mut().find(|queued| queued.id == id).ok_or_else(|| tr("remoteQueuedGone").to_string())?;
    queued.text = text;
    cx.notify();
    Ok(())
  }

  /// Takes a waiting message out of the queue.
  pub(crate) fn cancel_queued(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    let at = self.later.0.iter().position(|queued| queued.id == id).ok_or_else(|| tr("remoteQueuedGone").to_string())?;
    self.later.0.remove(at);
    cx.notify();
    Ok(())
  }
}
