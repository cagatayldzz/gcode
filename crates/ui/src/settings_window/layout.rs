//! The cards of the Layout and Conversations pages: which parts of the window show, and how conversations are read.

use super::{card, row, SettingsWindow};
use crate::components::choice_menu;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::*;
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

  /// The choices about which panels of the window show and where.
  pub(super) fn panels_card(&self, cx: &App) -> Div {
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
    card(
      &palette,
      vec![
        row("icons/panel-left.svg", tr("layoutShowSidebar"), tr("layoutShowSidebarHint"), sidebar, cx),
        row("icons/panel-bottom.svg", tr("layoutTerminalSide"), tr("layoutTerminalSideHint"), self.terminal_dock_control(cx), cx),
      ],
    )
  }

  /// The choices about the parts inside those panels.
  pub(super) fn parts_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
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
    )
  }

  /// The choices about how conversations are read.
  pub(super) fn reading_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
      &palette,
      vec![
        self.switch_row(
          "icons/list-tree.svg",
          "expand-tool-steps",
          tr("conversationsExpandSteps"),
          tr("conversationsExpandStepsHint"),
          preferences.expand_tool_steps,
          |preferences, value| preferences.expand_tool_steps = value,
          cx,
        ),
        self.switch_row(
          "icons/pencil.svg",
          "assistant-titles",
          tr("conversationsAssistantTitles"),
          tr("conversationsAssistantTitlesHint"),
          preferences.assistant_titles,
          |preferences, value| preferences.assistant_titles = value,
          cx,
        ),
      ],
    )
  }
}
