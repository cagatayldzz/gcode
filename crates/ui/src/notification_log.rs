//! The notification history behind the "Show Notifications" dialog: filled by [`crate::failure`], persisted on every change.

use std::sync::{Mutex, MutexGuard, OnceLock};
use ws_storage::{Notice, NotificationHistory};

// Present only after `start`, so code that runs without an application (tests) never writes the user's data folder.
static HISTORY: OnceLock<Mutex<NotificationHistory>> = OnceLock::new();

/// Load the saved history; failures shown from now on are added to it.
pub(crate) fn start() {
  let _ = HISTORY.set(Mutex::new(NotificationHistory::load(&NotificationHistory::default_path())));
}

// The history, when started. A poisoned lock still holds a usable list.
fn lock() -> Option<MutexGuard<'static, NotificationHistory>> {
  HISTORY.get().map(|history| history.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

// Write the history after a change; a failure to save is logged, never shown, since showing it would add to the history.
fn save(history: &NotificationHistory) {
  if let Err(error) = history.save(&NotificationHistory::default_path()) {
    ws_activity::record("ui", || format!("could not save the notification history: {error}"));
  }
}

/// Keep a failure that was shown.
pub(crate) fn record(message: &str) {
  let Some(mut history) = lock() else { return };
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
  history.push(now, message);
  save(&history);
}

/// The kept notifications, newest first.
pub(crate) fn notices() -> Vec<Notice> {
  lock().map(|history| history.notices.clone()).unwrap_or_default()
}

/// Remove one notification, or all of them with `None`.
pub(crate) fn dismiss(index: Option<usize>) {
  let Some(mut history) = lock() else { return };
  match index {
    Some(index) => {
      history.dismiss(index);
    }
    None => history.clear(),
  }
  save(&history);
}
