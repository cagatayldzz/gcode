//! Safe start: what the first window does after a launch that did not finish (see `ws_storage::begin_launch`), and the wait that
//! startup messages need before the window can show them.

use super::*;

/// How many times a startup message waits for the window's root layer before it is dropped.
const ROOT_WAIT_ATTEMPTS: u32 = 40;

/// The pause between two checks for the window's root layer.
const ROOT_WAIT_INTERVAL: Duration = Duration::from_millis(50);

impl Workspace {
  /// Runs `deliver` once the window's root layer (which owns the notifications) exists. On startup the Kit attaches that layer only
  /// after the workspace constructor returns, and a deferred callback can still run before it. Pushing a notification without the
  /// layer panics, and a panic there unwinds into the platform's launch handler and aborts the app. So this waits, and gives up quietly
  /// if the layer never comes or the window closes first.
  pub(super) fn when_window_ready(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
    deliver: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
  ) {
    let mut deliver = Some(deliver);
    cx.spawn_in(window, async move |this, cx| {
      for _ in 0..ROOT_WAIT_ATTEMPTS {
        let done = this.update_in(cx, |this, window, cx| {
          // The layer is not attached yet: try again on the next tick.
          if !matches!(window.root::<gpui_kit::base::Root>(), Some(Some(_))) {
            return false;
          }
          if let Some(deliver) = deliver.take() {
            deliver(this, window, cx);
          }
          true
        });
        // A closed workspace ends the wait, and so does a delivered message.
        if done.unwrap_or(true) {
          return;
        }
        cx.background_executor().timer(ROOT_WAIT_INTERVAL).await;
      }
    })
    .detach();
  }

  /// Tells the user that this window opened without restoring anything, and how to get back to the project.
  pub(super) fn announce_safe_start(&mut self, outcome: ws_storage::LaunchOutcome, window: &mut Window, cx: &mut Context<Self>) {
    let reason =
      if outcome.forced { "Safe mode was requested".to_string() } else { format!("{} did not finish starting the last time", ws_product::NAME) };
    let message =
      format!("{reason}, so no project was opened. Pick a project to continue. Crash reports are in the logs folder of the data directory.");
    self.when_window_ready(window, cx, move |_, window, cx| {
      window.push_notification(Notification::warning(message), cx);
    });
  }

  /// Offers the welcome dialog once, to someone who has no project yet. A safe start already has a message to show, and someone who
  /// has projects does not need an introduction.
  pub(super) fn offer_welcome(&mut self, safe_start: bool, window: &mut Window, cx: &mut Context<Self>) {
    let preferences = self.settings.read(cx).preferences.clone();
    if safe_start || preferences.welcome_shown || !self.projects.projects.is_empty() {
      return;
    }
    self.when_window_ready(window, cx, |this, window, cx| {
      // It is remembered as shown as soon as it opens, so closing the window with Escape does not bring it back every launch.
      this.settings.update(cx, |model, cx| {
        model.preferences.welcome_shown = true;
        cx.notify();
      });
      this.show_welcome(&crate::ShowWelcome, window, cx);
    });
  }

  /// The welcome dialog: a few optional steps, each a button that runs the same action as its menu and key do. Every button can be
  /// reached and pressed with the keyboard.
  pub(super) fn show_welcome(&mut self, _: &crate::ShowWelcome, window: &mut Window, cx: &mut Context<Self>) {
    use crate::strings::{text, Locale};
    let locale = Locale::from_tag(&self.settings.read(cx).preferences.locale);
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, _| {
      let step = |id: &'static str, label: &'static str, action: fn() -> Box<dyn Action>| {
        Button::new(id).w_full().justify_start().label(text(locale, label)).on_click(move |_, window, cx| {
          window.close_dialog(cx);
          window.dispatch_action(action(), cx);
        })
      };
      dialog.centered_modal().title(text(locale, "welcome.title")).width(px(460.)).p_5().child(
        v_flex()
          .gap_3()
          .child(Label::new(text(locale, "welcome.intro")).text_color(muted))
          .child(step("welcome-add-project", "welcome.add_project", || Box::new(crate::AddProject)))
          .child(step("welcome-connect", "welcome.connect", || Box::new(crate::OpenSettings)))
          .child(step("welcome-restore", "welcome.restore", || Box::new(crate::RestoreFromBackup)))
          .child(step("welcome-shortcuts", "welcome.shortcuts", || Box::new(crate::ShowShortcuts)))
          .child(Button::new("welcome-skip").ghost().label(text(locale, "welcome.skip")).on_click(|_, window, cx| window.close_dialog(cx))),
      )
    });
  }
}
