//! The Layout and Conversations pages: which parts of the window show, and how conversations are read.

use super::look::Tint;
use super::{card, row, section, SettingsWindow};
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{h_flex, v_flex},
  *,
};
use ws_storage::TerminalDock;

impl SettingsWindow {
  /// The side the terminal panel shows on, one button each.
  fn terminal_dock_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.preferences(cx).terminal_dock;
    let sides = [
      (TerminalDock::Right, "dock-right", tr("commonRight")),
      (TerminalDock::Bottom, "dock-bottom", tr("commonBottom")),
      (TerminalDock::Full, "dock-full", tr("commonFullArea")),
    ];
    h_flex().gap_1().children(sides.map(|(dock, id, label)| {
      let workspace = self.workspace.clone();
      Self::choice(id, label, current == dock, cx)
        .on_click(move |_, _, cx| workspace.update(cx, |workspace, cx| workspace.set_terminal_dock(dock, cx)))
    }))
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
        row(("icons/panel-left.svg", Tint::Blue), tr("layoutShowSidebar"), tr("layoutShowSidebarHint"), sidebar, cx),
        row(("icons/panel-bottom.svg", Tint::Purple), tr("layoutTerminalSide"), tr("layoutTerminalSideHint"), self.terminal_dock_control(cx), cx),
      ],
    );
    let parts = card(
      &palette,
      vec![
        self.switch_row(
          ("icons/eye.svg", Tint::Cyan),
          "preview-editors",
          tr("layoutPreviewTabs"),
          tr("layoutPreviewTabsHint"),
          preferences.preview_editors,
          |preferences, value| preferences.preview_editors = value,
          cx,
        ),
        self.switch_row(
          ("icons/panel-bottom.svg", Tint::Orange),
          "status-footer",
          tr("layoutStatusBand"),
          tr("layoutStatusBandHint"),
          !preferences.hide_status_footer,
          |preferences, value| preferences.hide_status_footer = !value,
          cx,
        ),
      ],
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
        ("icons/list-tree.svg", Tint::Blue),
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
