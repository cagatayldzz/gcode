//! What the pages of Settings ask of the window: layout changes, the list of conversations and capturing another window.

use super::*;
use crate::chat::Chat;
use crate::strings::{tr, trf};
use std::process::Command;
use ws_storage::TerminalDock;

/// Lets the user click a window and saves a picture of it.
const CAPTURE_WINDOW: &str = include_str!("../../scripts/capture_window.sh");

impl Workspace {
  /// Shows or hides the sidebar and keeps the choice.
  pub(crate) fn set_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
    self.sidebar_visible = visible;
    self.remember_layout(cx);
    cx.notify();
  }

  /// Moves the terminal panel and keeps the choice.
  pub(crate) fn set_terminal_dock(&mut self, dock: TerminalDock, cx: &mut Context<Self>) {
    self.terminal_place = dock;
    self.remember_layout(cx);
    cx.notify();
  }

  /// Every conversation of the window.
  pub(crate) fn conversations(&self) -> &[Entity<Chat>] {
    &self.chats
  }

  /// How many conversations have an assistant at work.
  pub(crate) fn working_conversations(&self, cx: &App) -> usize {
    self.chats.iter().filter(|chat| chat.read(cx).conversation.working).count()
  }

  /// Whether this window's profile wants to be asked before quitting stops an assistant.
  pub(crate) fn asks_before_quit(&self, cx: &App) -> bool {
    self.settings.read(cx).preferences.confirm_quit
  }

  /// Whether this window's profile wants the computer kept awake now.
  pub(crate) fn wants_awake(&self, cx: &App) -> bool {
    // Only while the server really listens: switched on but failing to start, it has nothing to stay awake for.
    let reachable = cx.try_global::<crate::remote::RemoteAccess>().is_some_and(|remote| remote.serving());
    self.settings.read(cx).preferences.keep_awake.holds(self.working_conversations(cx) > 0, reachable)
  }

  /// Asks the user to click a window of any application, then attaches its picture to a new conversation.
  pub(crate) fn capture_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(crate::failure(tr("commonOpenProjectFirst")), cx);
      return;
    }
    let folder = ws_storage::data_dir().join("attachments");
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    let file = folder.join(format!("{time}-window.png"));
    let picture = file.clone();
    // The program waits for the click, so it runs away from the interface thread.
    let work = cx.background_executor().spawn(async move {
      std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
      let status = Command::new("sh").args(["-c", CAPTURE_WINDOW, "capture"]).arg(&picture).status().map_err(|error| error.to_string())?;
      // Escape ends the program without a picture, which is not a failure.
      Ok::<bool, String>(status.success() && picture.is_file())
    });
    cx.spawn_in(window, async move |this, cx| {
      let taken = work.await;
      let _ = this.update_in(cx, |this, window, cx| match taken {
        Ok(true) => {
          this.compose_with("", window, cx);
          this.add_composer_attachment(file, window, cx);
        }
        Ok(false) => {}
        Err(error) => window.push_notification(crate::failure(trf("appSnapCaptureFailed", &[&error])), cx),
      });
    })
    .detach();
  }
}
