//! What the app remembers about backups of this machine: when the last one was made and whether a password was set for its secrets.
//! Never the password, and never anything that opens a backup. It lives in the data folder as `backup_state.json` and is not part of a
//! backup, because it describes this machine.

use serde_json::{json, Value};
use std::{io, path::Path};

/// The file in the data folder.
const FILE: &str = "backup_state.json";

/// The facts kept about the backups of this machine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BackupState {
  /// When the last backup was written, in seconds since the epoch.
  pub last_backup: Option<u64>,
  /// Whether the last backup sealed secrets under a password (the password is never kept).
  pub secrets_password_set: bool,
  /// Whether a recovery key was made for the last backup (the key is never kept).
  pub recovery_key_made: bool,
  /// When a backup was last tried, whether or not it worked, in seconds since the epoch.
  pub last_attempt: Option<u64>,
  /// The size of the last backup in bytes.
  pub last_size: Option<u64>,
  /// Where the last backup went (a file or a folder).
  pub last_destination: Option<String>,
  /// Why the last attempt failed; `None` after a backup that worked.
  pub last_error: Option<String>,
}

impl BackupState {
  /// Reads the state; a missing or damaged file gives an empty one.
  pub fn load(data_dir: &Path) -> Self {
    let Some(Value::Object(root)) = crate::read_json(&crate::data_file(data_dir, FILE)) else { return Self::default() };
    Self {
      last_backup: root.get("last_backup").and_then(Value::as_u64),
      secrets_password_set: root.get("secrets_password_set").and_then(Value::as_bool).unwrap_or(false),
      recovery_key_made: root.get("recovery_key_made").and_then(Value::as_bool).unwrap_or(false),
      last_attempt: root.get("last_attempt").and_then(Value::as_u64),
      last_size: root.get("last_size").and_then(Value::as_u64),
      last_destination: root.get("last_destination").and_then(Value::as_str).map(str::to_owned),
      last_error: root.get("last_error").and_then(Value::as_str).map(str::to_owned),
    }
  }

  /// Writes the state.
  pub fn save(&self, data_dir: &Path) -> io::Result<()> {
    let value = json!({
      "last_backup": self.last_backup,
      "secrets_password_set": self.secrets_password_set,
      "recovery_key_made": self.recovery_key_made,
      "last_attempt": self.last_attempt,
      "last_size": self.last_size,
      "last_destination": self.last_destination,
      "last_error": self.last_error,
    });
    crate::write_json(&crate::data_file(data_dir, FILE), &value)
  }
}
