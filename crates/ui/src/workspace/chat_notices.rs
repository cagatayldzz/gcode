//! Notifications about the work of one conversation. They are on screen only while that conversation is, so that what one thread
//! reports does not cover another one or the window of a new thread. One that closes by itself is shown once: leaving its
//! conversation ends it. One that waits for the user comes back with its conversation until it is closed.

use super::*;
use gpui_kit::component::notification::NotificationType;
use std::rc::Rc;

/// Tells these notifications apart from those about the window or the project.
struct ChatNotice;

/// One notification that was not closed yet.
struct Notice {
  chat: String,
  /// Tells this showing apart from an earlier one; `None` while the conversation is off screen.
  showing: Option<u64>,
  /// Whether it stands until the user closes it. The kit does not tell this about a built notification.
  stays: bool,
  /// A notification cannot be shown twice, so it is made anew each time its conversation comes back.
  build: Rc<dyn Fn() -> Notification>,
}

/// The notifications of the window's conversations.
#[derive(Default)]
pub(super) struct ChatNotices {
  list: Vec<Notice>,
  /// The number of the latest showing.
  shown: u64,
  /// The conversation whose notifications are on screen.
  front: Option<String>,
}

impl ChatNotices {
  /// Drops what was said about a conversation that is gone.
  pub(super) fn forget(&mut self, chat: &str) {
    self.list.retain(|notice| notice.chat != chat);
  }
}

// Showing and hiding the notifications along with their conversations.
impl Workspace {
  /// Says `message` in the conversation `chat`. A failure goes to the notification history at once, seen or not.
  pub(super) fn tell_chat(
    &mut self,
    chat: &str,
    kind: NotificationType,
    message: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let message = message.into();
    if matches!(kind, NotificationType::Error) {
      // Only the record is wanted here; the notification itself is made when it is shown.
      let _ = crate::failure(message.clone());
    }
    self.queue_notice(chat, false, move || Notification::new().message(message.clone()).with_type(kind), window, cx);
  }

  /// The same for a notification with more than a message, which stays until the user closes it: `build` turns autohiding off
  /// (`autohide(false)` or an action). It must not set `on_close`, which is taken here.
  pub(super) fn tell_chat_with(&mut self, chat: &str, build: impl Fn() -> Notification + 'static, window: &mut Window, cx: &mut Context<Self>) {
    self.queue_notice(chat, true, build, window, cx);
  }

  /// Keeps a notification for its conversation and shows it if that one is on screen.
  fn queue_notice(&mut self, chat: &str, stays: bool, build: impl Fn() -> Notification + 'static, window: &mut Window, cx: &mut Context<Self>) {
    self.chat_notices.list.push(Notice { chat: chat.to_string(), showing: None, stays, build: Rc::new(build) });
    self.sync_chat_notices(window, cx);
  }

  /// Takes down the notifications of a conversation that left the screen and puts up those of the one that came.
  pub(super) fn sync_chat_notices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Settings cover the conversation without letting go of it.
    let front = self.shown_chat.clone().or_else(|| self.panel_chat()).filter(|_| self.app_settings.is_none());
    let front = front.map(|chat| chat.read(cx).conversation.id.clone());
    let notices = &mut self.chat_notices;
    if notices.front != front {
      // Those that wait for the user keep their place in the list, so they return with their conversation. The others were seen
      // and are done with: made anew they would start their time over.
      notices.list.retain_mut(|notice| match notice.showing.take() {
        Some(showing) => {
          window.remove_notification1::<ChatNotice>(showing as usize, cx);
          notice.stays
        }
        None => true,
      });
      notices.front = front;
    }
    let workspace = cx.entity().downgrade();
    for notice in notices.list.iter_mut().filter(|notice| notice.showing.is_none() && notices.front.as_ref() == Some(&notice.chat)) {
      notices.shown += 1;
      let (showing, workspace) = (notices.shown, workspace.clone());
      notice.showing = Some(showing);
      // Closed by the user or by its own time, it is done with. One taken down above no longer has this number.
      let notification = (notice.build)().id1::<ChatNotice>(showing as usize).on_close(move |_, cx| {
        let workspace = workspace.clone();
        cx.defer(move |cx| {
          let _ = workspace.update(cx, |this, _| this.chat_notices.list.retain(|notice| notice.showing != Some(showing)));
        });
      });
      window.push_notification(notification, cx);
    }
  }
}
