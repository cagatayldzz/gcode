//! Telling the user that a conversation went quiet, also when it is not the one on screen or the app is in the background.

use super::*;
use crate::chat::Chat;
use crate::strings::trf;

/// Shows a notification of the system; a file of its own, built in here.
#[cfg(target_os = "macos")]
const NOTIFY_SCRIPT: &str = include_str!("notify.applescript");

/// How long the system's scripting may take to show it.
#[cfg(target_os = "macos")]
const NOTIFY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

// The alert of a stuck turn.
impl Workspace {
  /// Raises a notification in the window, and one of the system while the window is not the active one.
  pub(super) fn tell_stalled(&mut self, chat: &Entity<Chat>, step: &str, window: &mut Window, cx: &mut Context<Self>) {
    let title = crate::mentions::readable_title(&chat.read(cx).conversation.title);
    let message = trf("No progress in \"{title}\". Open it to keep waiting or to stop the step.", &[&title]);
    window.push_notification(Notification::warning(message.clone()), cx);
    if !window.is_window_active() {
      notify_system(format!("{message}\n{step}"), cx);
    }
  }
}

/// Shows a notification of the system, off the interface thread.
#[cfg(target_os = "macos")]
fn notify_system(message: String, cx: &mut App) {
  let task = cx.background_executor().spawn(async move {
    let invocation = ws_process::Invocation::new("osascript").args(["-e", NOTIFY_SCRIPT, &message, ws_product::NAME]).timeout(NOTIFY_LIMIT);
    // The notification in the window is there either way, so a failure is only logged.
    if let Err(failure) = ws_process::run(&invocation, None) {
      ws_activity::error("chat", || format!("could not show a system notification: {}", failure.detail()));
    }
  });
  task.detach();
}

/// Other systems only get the notification in the window.
#[cfg(not(target_os = "macos"))]
fn notify_system(_message: String, _cx: &mut App) {}
