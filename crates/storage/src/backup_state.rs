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
}

impl BackupState {
  /// Reads the state; a missing or damaged file gives an empty one.
  pub fn load(data_dir: &Path) -> Self {
    let Some(Value::Object(root)) = crate::read_json(&data_dir.join(FILE)) else { return Self::default() };
    Self {
      last_backup: root.get("last_backup").and_then(Value::as_u64),
      secrets_password_set: root.get("secrets_password_set").and_then(Value::as_bool).unwrap_or(false),
      recovery_key_made: root.get("recovery_key_made").and_then(Value::as_bool).unwrap_or(false),
    }
  }

  /// Writes the state.
  pub fn save(&self, data_dir: &Path) -> io::Result<()> {
    let value = json!({
      "last_backup": self.last_backup,
      "secrets_password_set": self.secrets_password_set,
      "recovery_key_made": self.recovery_key_made,
    });
    crate::write_json(&data_dir.join(FILE), &value)
  }
}
