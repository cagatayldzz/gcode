//! Tests that drive the real window: conversations, their history and the project picker. The files share one test binary,
//! because each binary of the interface takes long to link.

use std::sync::{Mutex, MutexGuard};

// The stand-in for the service that writes commit messages.
#[path = "../common/commit_service.rs"]
mod commit_service;

mod chat_frames;
mod chat_turns;
mod history_budget;
mod mention_picker;

/// The environment, and with it the data directory, belongs to the whole process, so every test takes its turn here.
fn turn() -> MutexGuard<'static, ()> {
  static TURN: Mutex<()> = Mutex::new(());
  TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
