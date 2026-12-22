//! The usage button at the foot of the thread column, and asking the assistants how much of their limits is taken.

use super::*;
use crate::{agent_accounts::read_usage, assistants::enabled};
use std::time::Duration;
use ws_conversation::Usage;

/// How long after a window opens the first question is asked, so that opening is not slowed by it.
pub(super) const FIRST: Duration = Duration::from_secs(3);

/// How long between two questions to the assistants.
const ROUND: Duration = Duration::from_secs(300);

impl Workspace {
  /// Asks each assistant that can say for the usage of the account new conversations use, now and every few minutes. Turned off
  /// with the update checks, and in the simulator, so that neither starts a program by itself.
  pub(super) fn watch_usage(first: Duration, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(first).await;
      loop {
        // Read again each round: the accounts and the assistants in use change in Settings.
        let Ok(asked) = this.update(cx, |this, cx| this.usage_questions(cx)) else { break };
        for (agent, program, variable, folder) in asked {
          let id = agent.clone();
          let answer = cx.background_executor().spawn(async move { read_usage(&agent, &program, &variable, folder) }).await;
          let kept = this.update(cx, |this, cx| {
            // A question that got no answer leaves the last one standing.
            if let Some(usage) = answer {
              this.usage.insert(id, usage);
              cx.notify();
            }
          });
          if kept.is_err() {
            return;
          }
        }
        cx.background_executor().timer(ROUND).await;
      }
    })
  }

  /// What to ask: the assistant, its program, and where the sign-in of the chosen account is.
  fn usage_questions(&self, cx: &App) -> Vec<(String, String, String, Option<PathBuf>)> {
    let preferences = &self.settings.read(cx).preferences;
    if !preferences.check_updates || ws_simulations::is_active(cx) {
      return Vec::new();
    }
    enabled(&preferences.agents)
      .into_iter()
      .filter(|assistant| matches!(assistant.id.as_str(), "claude" | "codex"))
      .filter_map(|assistant| {
        let variable = assistant.account.as_ref()?.variable.clone();
        let folder = preferences.agents.selected_account(&assistant.id).map(ws_storage::AgentAccount::folder);
        Some((assistant.id, assistant.program, variable, folder))
      })
      .collect()
  }

  /// The one button at the foot of the column; the limits and what was used are in the window it opens.
  pub(super) fn render_usage_foot(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    div().flex_none().p_2().child(
      Button::new("usage-open")
        .ghost()
        .w_full()
        .h_8()
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .child(
          h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(Icon::empty().path("icons/gauge.svg").size_4().flex_none().text_color(muted))
            .child(div().flex_1().text_left().font_weight(FontWeight::SEMIBOLD).child("Usage"))
            .child(Icon::empty().path("icons/chevron-right.svg").size_4().flex_none().text_color(muted)),
        )
        .accessibility_label("Usage")
        .on_click(cx.listener(|this, _, window, cx| this.show_usage(window, cx))),
    )
  }

  /// Opens the usage window: the limits, and what the session logs of this computer say was used.
  fn show_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let agents = &self.settings.read(cx).preferences.agents;
    let assistants = enabled(agents).into_iter().filter_map(|assistant| {
      let agent = match assistant.id.as_str() {
        "claude" => ws_conversation::Agent::Claude,
        "codex" => ws_conversation::Agent::Codex,
        _ => return None,
      };
      let icon = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string());
      Some(crate::usage_window::Assistant { agent, id: assistant.id.clone(), name: assistant.name.clone().into(), icon: icon.into() })
    });
    let assistants: Vec<_> = assistants.collect();
    // The logs are beside each sign-in: the agent's own and those of the added accounts.
    let mut homes = crate::usage_window::own_homes();
    for account in &agents.accounts {
      let agent = match account.agent.as_str() {
        "claude" => ws_conversation::Agent::Claude,
        "codex" => ws_conversation::Agent::Codex,
        _ => continue,
      };
      homes.push((agent, account.folder()));
    }
    // A simulated run shows no real history.
    if ws_simulations::is_active(cx) {
      homes.clear();
    }
    let logs = self.usage_logs.clone();
    let workspace = cx.entity();
    let limits = self.usage.clone();
    let view = cx.new(|cx| crate::usage_window::UsageView::new(workspace, assistants, limits, homes, logs, cx));
    let width = window.rem_size() * 40.;
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("Usage").width(width).p_5().child(view.clone()));
  }

  /// Asks the assistants for their limits again now, as the window's refresh button does.
  pub(crate) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
    self._usage = Self::watch_usage(Duration::ZERO, cx);
  }

  /// The limits as they were last answered, by assistant.
  pub(crate) fn usage_limits(&self) -> &std::collections::HashMap<String, Usage> {
    &self.usage
  }
}
