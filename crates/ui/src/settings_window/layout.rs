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

  /// The most tokens a message, a conversation and a workflow may reach before the app asks.
  pub(super) fn limits_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let limit = |id: &'static str, current: u64, set: fn(&mut ws_storage::Preferences, u64)| {
      // A value written by hand stays offered, so that looking at the page never changes it.
      let mut choices = vec![0, 50_000, 200_000, 1_000_000, 5_000_000, 20_000_000];
      if !choices.contains(&current) {
        choices.push(current);
      }
      let labels = choices.iter().map(|tokens| match tokens {
        0 => tr("commonOff").into(),
        1_000_000.. => SharedString::from(format!("{}M", *tokens as f64 / 1_000_000.)),
        _ => SharedString::from(format!("{}k", *tokens as f64 / 1_000.)),
      });
      let (labels, chosen) = (labels.collect(), choices.iter().position(|tokens| *tokens == current).unwrap_or(0));
      let store = self.store.clone();
      let pick = std::rc::Rc::new(move |position: usize, cx: &mut App| store.update(cx, |preferences| set(preferences, choices[position])));
      choice_menu(id, labels, chosen, pick)
    };
    let turn = limit("cap-turn", preferences.cap_turn, |preferences, value| preferences.cap_turn = value);
    let thread = limit("cap-thread", preferences.cap_thread, |preferences, value| preferences.cap_thread = value);
    let workflow = limit("cap-workflow", preferences.cap_workflow, |preferences, value| preferences.cap_workflow = value);
    card(
      &palette,
      vec![
        row("icons/gauge.svg", tr("spendingCapTurn"), tr("spendingCapTurnHint"), turn, cx),
        row("icons/gauge.svg", tr("spendingCapThread"), tr("spendingCapThreadHint"), thread, cx),
        row("icons/gauge.svg", tr("spendingCapWorkflow"), tr("spendingCapWorkflowHint"), workflow, cx),
      ],
    )
  }

  /// The choices about how conversations are read and what their assistants are given.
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
        self.switch_row(
          "icons/globe.svg",
          "app-tools",
          tr("conversationsAppTools"),
          tr("conversationsAppToolsHint"),
          preferences.app_tools,
          |preferences, value| preferences.app_tools = value,
          cx,
        ),
      ],
    )
  }
}
