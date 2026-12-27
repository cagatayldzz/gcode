//! Telling the user that a conversation went quiet, also when it is not the one on screen or the app is in the background.

use super::{
  system_alert::{chat_tag, notify_system},
  *,
};
use crate::chat::Chat;
use crate::strings::trf;

// The alert of a stuck turn.
impl Workspace {
  /// Raises a notification in the window, and one of the system while the window is not the active one.
  pub(super) fn tell_stalled(&mut self, chat: &Entity<Chat>, step: &str, window: &mut Window, cx: &mut Context<Self>) {
    let title = crate::mentions::readable_title(&chat.read(cx).conversation.title);
    let message = trf("stallAlertNoProgress", &[&title]);
    window.push_notification(Notification::warning(message.clone()), cx);
    if !window.is_window_active() {
      let tag = chat_tag(&chat.read(cx).conversation.id);
      notify_system(tag, format!("{message}\n{step}"), cx);
    }
  }
}
