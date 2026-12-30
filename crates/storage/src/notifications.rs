//! The failures the interface showed as notifications, kept so one that was dismissed or missed can be read again.

use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
};

/// How many notifications are kept; the oldest are dropped first.
pub const KEPT_NOTIFICATIONS: usize = 100;

/// The longest message kept, in characters: a failure can carry a whole command's output.
pub const LONGEST_MESSAGE: usize = 2_000;

/// One notification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notice {
  /// When it was shown, in seconds since 1970.
  pub time: u64,
  pub message: String,
}

/// The kept notifications (`notifications.json`), newest first.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NotificationHistory {
  pub notices: Vec<Notice>,
}

impl NotificationHistory {
  /// Locate the file shared by every profile.
  pub fn default_path() -> PathBuf {
    crate::data_file(&crate::data_dir(), "notifications.json")
  }

  /// Reads the history; a missing or damaged file gives an empty one.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::NOTIFICATIONS) else { return Self::default() };
    let notices = root
      .get("notices")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| Some(Notice { time: item.get("time")?.as_u64()?, message: item.get("message")?.as_str()?.to_owned() }))
      .take(KEPT_NOTIFICATIONS)
      .collect();
    Self { notices }
  }

  /// Persist the history.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let notices: Vec<Value> = self.notices.iter().map(|notice| json!({ "time": notice.time, "message": notice.message })).collect();
    crate::write_document(path, &crate::NOTIFICATIONS, json!({ "notices": notices }))
  }

  /// Adds a notification at the front and drops what no longer fits.
  pub fn push(&mut self, time: u64, message: &str) {
    let message: String = message.chars().take(LONGEST_MESSAGE).collect();
    self.notices.insert(0, Notice { time, message });
    self.notices.truncate(KEPT_NOTIFICATIONS);
  }

  /// Removes the notification at this place; returns whether there was one.
  pub fn dismiss(&mut self, index: usize) -> bool {
    if index >= self.notices.len() {
      return false;
    }
    self.notices.remove(index);
    true
  }

  /// Removes every notification.
  pub fn clear(&mut self) {
    self.notices.clear();
  }
}
