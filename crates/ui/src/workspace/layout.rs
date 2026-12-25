//! How the window is arranged: where the terminal panel docks, layout presets and Zen Mode. Only what is
//! shown changes; open files and running shells stay as they are.

use super::{TerminalPlace, Workspace};
use crate::strings::tr;
use gpui_kit::{
  component::{notification::Notification, WindowExt as _},
  *,
};

impl Workspace {
  /// Keep the sidebar and the terminal side for the next start.
  pub(super) fn remember_layout(&mut self, cx: &mut Context<Self>) {
    let (hidden, dock) = (!self.sidebar_visible, self.terminal_place);
    let preferences = &self.settings.read(cx).preferences;
    if preferences.sidebar_hidden != hidden || preferences.terminal_dock != dock {
      crate::settings::Store(self.settings.clone()).update(cx, |preferences| {
        preferences.sidebar_hidden = hidden;
        preferences.terminal_dock = dock;
      });
    }
  }

  /// Show only the editor and the terminals, or bring the rest back as it was.
  pub(super) fn toggle_zen_mode(&mut self, _: &crate::ToggleZenMode, window: &mut Window, cx: &mut Context<Self>) {
    self.zen = !self.zen;
    if self.zen {
      // Settings belong to the chrome that is being hidden.
      self.leave_settings();
      self.app_settings = None;
      // Focus must not stay in a part that is no longer drawn.
      self.focus_handle.focus(window, cx);
      window.push_notification(Notification::info(tr("layoutZenModePressSame")), cx);
    }
    cx.notify();
  }

  /// The sidebar with the editor, no terminal.
  pub(super) fn layout_editor(&mut self, _: &crate::LayoutEditor, window: &mut Window, cx: &mut Context<Self>) {
    self.zen = false;
    self.sidebar_visible = true;
    self.app_settings = None;
    self.leave_settings();
    if self.terminal_visible() {
      self.system_terminal = false;
      self.hide_terminal(window, cx);
    }
    self.remember_layout(cx);
    cx.notify();
  }

  /// The terminals under the editor.
  pub(super) fn layout_terminal_below(&mut self, _: &crate::LayoutTerminalBelow, window: &mut Window, cx: &mut Context<Self>) {
    self.dock_terminal(TerminalPlace::Bottom, window, cx);
  }

  /// The terminals over the right of the editor.
  pub(super) fn layout_terminal_beside(&mut self, _: &crate::LayoutTerminalBeside, window: &mut Window, cx: &mut Context<Self>) {
    self.dock_terminal(TerminalPlace::Right, window, cx);
  }

  /// Show the terminals at a side, with the sidebar.
  fn dock_terminal(&mut self, place: TerminalPlace, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info(tr("commonOpenProjectShow")), cx);
      return;
    }
    self.sidebar_visible = true;
    self.app_settings = None;
    self.terminal_place = place;
    self.show_terminal(window, cx);
    self.remember_layout(cx);
  }
}
