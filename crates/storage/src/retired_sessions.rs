//! The assistant sessions of deleted conversations (`retired_sessions.json`). What they used was still used through the app, and only
//! their ids say which session logs on this computer are its own.

use std::{fs, io, path::Path};

/// The file, in the data folder.
const FILE: &str = "retired_sessions.json";

/// The ids kept so far; none when the file is missing or unreadable.
pub fn retired_sessions(data: &Path) -> Vec<String> {
  fs::read(crate::data_file(data, FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Adds the ids of a conversation that is going away.
pub fn retire_sessions<'a>(data: &Path, sessions: impl IntoIterator<Item = &'a String>) -> io::Result<()> {
  let mut kept = retired_sessions(data);
  let before = kept.len();
  for session in sessions {
    if !kept.contains(session) {
      kept.push(session.clone());
    }
  }
  if kept.len() == before {
    return Ok(());
  }
  crate::write_atomic(&crate::data_file(data, FILE), &serde_json::to_vec(&kept)?)
}
