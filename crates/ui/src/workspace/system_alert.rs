//! Notifications of the system, sent in the app's own name so that activating one comes back to the app.

use super::*;
use gpui_kit::{SystemNotification, SystemNotificationResponse};

/// Starts the tag of a notification about one conversation; the conversation's id follows it.
const CHAT_TAG: &str = "chat/";

/// The tag of the notifications about the conversation `id`; a newer one replaces the one before it.
pub(super) fn chat_tag(id: &str) -> String {
  format!("{CHAT_TAG}{id}")
}

/// Shows a notification of the system. The platform posts it off the interface thread, and only from an app bundle.
pub(super) fn notify_system(tag: String, message: String, cx: &App) {
  cx.show_system_notification(SystemNotification { tag: tag.into(), title: ws_product::NAME.into(), body: message.into(), actions: Vec::new() });
}

/// Listens for the user activating one of the notifications.
pub(crate) fn init(cx: &mut App) {
  cx.on_system_notification_response(open_notified);
}

/// Brings the app forward, and with it the conversation the notification was about, in whichever window holds it.
fn open_notified(response: SystemNotificationResponse, cx: &mut App) {
  cx.activate(true);
  let Some(id) = response.tag.strip_prefix(CHAT_TAG) else { return };
  for handle in cx.windows() {
    let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { continue };
    let shown = root.update(cx, |root, window, cx| {
      let Ok(workspace) = root.view().clone().downcast::<Workspace>() else { return false };
      workspace.update(cx, |this, cx| {
        let Some(chat) = this.chats.iter().find(|chat| chat.read(cx).conversation.id == id).cloned() else { return false };
        window.activate_window();
        this.show_chat(&chat, window, cx);
        true
      })
    });
    // A conversation is held by one window only.
    if shown.unwrap_or(false) {
      return;
    }
  }
}
