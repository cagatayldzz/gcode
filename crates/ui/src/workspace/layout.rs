//! How the window is arranged: where the terminal panel docks, dragging it elsewhere (an experiment), layout presets and Zen Mode. Only what is
//! shown changes; open files and running shells stay as they are.

use super::{TerminalPlace, Workspace};
use crate::strings::tr;
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{h_flex, label::Label, notification::Notification, v_flex, ActiveTheme as _, WindowExt as _},
  *,
};

/// The terminal panel being dragged to another side.
struct DraggedTerminalPanel;

/// What follows the pointer while the panel is dragged.
struct PanelDragPreview;

impl Render for PanelDragPreview {
  /// A small label naming what is being moved.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div().px_2().py_1().rounded_md().bg(cx.theme().popover).border_1().border_color(cx.theme().border).child("Terminal")
  }
}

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
      window.push_notification(Notification::info(tr("Zen Mode. Press the same shortcut, or Leave Zen Mode, to bring everything back.")), cx);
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
      window.push_notification(Notification::info(tr("Open a project to show its terminal.")), cx);
      return;
    }
    self.sidebar_visible = true;
    self.app_settings = None;
    self.terminal_place = place;
    self.show_terminal(window, cx);
    self.remember_layout(cx);
  }

  /// The strip at the top of the terminal panel that moves it when dragged.
  pub(super) fn terminal_grip(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.weak_entity();
    let line = colors(cx).border;
    h_flex()
      .id("terminal-grip")
      .w_full()
      .h_2()
      .flex_none()
      .justify_center()
      .items_center()
      .cursor_grab()
      .child(div().w_8().h_0p5().rounded_full().bg(line))
      .on_drag(DraggedTerminalPanel, move |_, _, _, cx| {
        let _ = workspace.update(cx, |this, cx| {
          this.dragging_terminal = true;
          cx.notify();
        });
        cx.new(|_| PanelDragPreview)
      })
  }

  /// The places the dragged panel can be dropped on, drawn over the main area while it is dragged.
  pub(super) fn terminal_drop_zones(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    // Without the experiment no grip starts a drag, and a drag left over from turning it off draws nothing.
    if !self.settings.read(cx).preferences.experiment_enabled(ws_storage::Experiment::TerminalDragDock)
      || !self.dragging_terminal
      || !cx.has_active_drag()
    {
      return None;
    }
    let zone = |id: &'static str, label: &'static str, place: TerminalPlace, cx: &mut Context<Self>| {
      let palette = colors(cx);
      v_flex()
        .id(id)
        .justify_center()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(palette.accent)
        .bg(palette.surface.opacity(0.85))
        .drag_over::<DraggedTerminalPanel>(move |zone, _, _, _| zone.bg(palette.hover))
        .child(Label::new(label).text_size(FONT_SIZE_SM))
        .on_drop(cx.listener(move |this, _: &DraggedTerminalPanel, window, cx| {
          this.dragging_terminal = false;
          this.dock_terminal(place, window, cx);
        }))
    };
    Some(
      h_flex()
        .absolute()
        .inset_0()
        .p_4()
        .gap_2()
        .items_stretch()
        .child(
          v_flex()
            .flex_1()
            .gap_2()
            .child(zone("dock-full", tr("Full area"), TerminalPlace::Full, cx).flex_1())
            .child(zone("dock-below", tr("Below the editor"), TerminalPlace::Bottom, cx).h_32()),
        )
        .child(zone("dock-beside", tr("Right of the editor"), TerminalPlace::Right, cx).w_64())
        .into_any_element(),
    )
  }
}
