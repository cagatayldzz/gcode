//! The one way to tell the user that something failed in a place with no window at hand, such as a save inside a model.

use crate::strings::trf;
use std::{
  fmt::Display,
  time::{Duration, Instant},
};

use gpui_kit::{component::WindowExt as _, App, AppContext as _, Global, SharedString, Window};

/// How long the same message stays quiet: a save that runs on every change would otherwise repeat it without end.
const REPEAT_AFTER: Duration = Duration::from_secs(60);

/// What was reported lately, and what still waits for a window to be shown in.
#[derive(Default)]
struct Reported {
  lately: Vec<(SharedString, Instant)>,
  waiting: Vec<SharedString>,
}

impl Global for Reported {}

/// Tells apart these notifications, so that a repeated one replaces itself on screen.
struct Failure;

/// Reports that the user's data could not be written; `what` names it, as in "the project list".
pub(crate) fn save_failed(what: &str, error: impl Display, cx: &mut App) {
  report(trf("Could not save {what}: {error}", &[&what, &error]), cx);
}

/// Shows a failure in the app window in front, or keeps it for the first window when none is open yet. It is logged and added to the
/// notification history at once, so one that happens while quitting is still found there.
pub(crate) fn report(message: impl Into<SharedString>, cx: &mut App) {
  let message = message.into();
  let reported = cx.default_global::<Reported>();
  reported.lately.retain(|(_, at)| at.elapsed() < REPEAT_AFTER);
  if reported.lately.iter().any(|(said, _)| *said == message) {
    return;
  }
  reported.lately.push((message.clone(), Instant::now()));
  ws_activity::error("ui", || message.to_string());
  crate::notification_log::record(&message);
  // The window may be in the middle of an update, so it is reached after this one is over.
  cx.defer(move |cx| {
    let front = cx.active_window().into_iter().chain(cx.windows()).find_map(|window| window.downcast::<gpui_kit::base::Root>());
    let shown = front.is_some_and(|front| cx.update_window(front.into(), |_, window, cx| push(message.clone(), window, cx)).is_ok());
    if !shown {
      cx.default_global::<Reported>().waiting.push(message);
    }
  });
}

/// Shows in a new window what failed before there was one.
pub(crate) fn show_waiting(window: &mut Window, cx: &mut App) {
  for message in std::mem::take(&mut cx.default_global::<Reported>().waiting) {
    push(message, window, cx);
  }
}

/// Puts one failure on screen.
fn push(message: SharedString, window: &mut Window, cx: &mut App) {
  let notification = gpui_kit::component::notification::Notification::error(message.clone()).id1::<Failure>(message);
  window.push_notification(notification, cx);
}
