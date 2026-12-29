//! The Layout and Conversations pages: which parts of the window show, and how conversations are read.

use super::{card, row, section, SettingsWindow};
use crate::components::choice_menu;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{component::v_flex, *};
use std::rc::Rc;
use ws_storage::TerminalDock;

impl SettingsWindow {
  /// The choice of the side the terminal panel shows on.
  fn terminal_dock_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.preferences(cx).terminal_dock;
    let sides = [TerminalDock::Right, TerminalDock::Bottom, TerminalDock::Full];
    let labels = vec![tr("commonRight").into(), tr("commonBottom").into(), tr("commonFullArea").into()];
    let chosen = sides.iter().position(|side| *side == current).unwrap_or(0);
    let workspace = self.workspace.clone();
    let pick = Rc::new(move |position: usize, cx: &mut App| workspace.update(cx, |workspace, cx| workspace.set_terminal_dock(sides[position], cx)));
    choice_menu("terminal-dock", labels, chosen, pick)
  }

  /// Build the choices about the parts of the window.
  pub(super) fn layout(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let workspace = self.workspace.clone();
    let sidebar = gpui_kit::component::switch::Switch::new("show-sidebar")
      .accessibility_label(tr("layoutShowSidebar"))
      .checked(!preferences.sidebar_hidden)
      .on_click(move |value, _, cx| {
        let visible = *value;
        workspace.update(cx, |workspace, cx| workspace.set_sidebar_visible(visible, cx))
      });
    let panels = card(
      &palette,
      vec![
        row("icons/panel-left.svg", tr("layoutShowSidebar"), tr("layoutShowSidebarHint"), sidebar, cx),
        row("icons/panel-bottom.svg", tr("layoutTerminalSide"), tr("layoutTerminalSideHint"), self.terminal_dock_control(cx), cx),
      ],
    );
    let parts = card(
      &palette,
      vec![self.switch_row(
        "icons/eye.svg",
        "preview-editors",
        tr("layoutPreviewTabs"),
        tr("layoutPreviewTabsHint"),
        preferences.preview_editors,
        |preferences, value| preferences.preview_editors = value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("layoutPanels"), panels)).child(section(tr("layoutParts"), parts))
  }

  /// Build the choices about conversations.
  pub(super) fn conversations(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let reading = card(
      &palette,
      vec![self.switch_row(
        "icons/list-tree.svg",
        "expand-tool-steps",
        tr("conversationsExpandSteps"),
        tr("conversationsExpandStepsHint"),
        preferences.expand_tool_steps,
        |preferences, value| preferences.expand_tool_steps = value,
        cx,
      )],
    );
    v_flex().gap_8().child(section(tr("generalDisplay"), reading))
  }
}
