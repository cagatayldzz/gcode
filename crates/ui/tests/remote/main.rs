//! What a paired phone does to a real window. The files share one test binary, because each binary of the interface takes long
//! to link.

use std::sync::{Mutex, MutexGuard};

// The stand-in for the service that writes commit messages.
#[path = "../common/commit_service.rs"]
mod commit_service;

mod automations;
mod continuation;
mod edit;
mod git;
mod language;
mod notes;
mod projects;
mod settings;
mod start;
mod tasks;
mod terminals;
mod threads;
mod tool_servers;
mod uploads;
mod work;

/// The environment, and with it the data directory, belongs to the whole process, so every test takes its turn here.
fn turn() -> MutexGuard<'static, ()> {
  static TURN: Mutex<()> = Mutex::new(());
  TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
