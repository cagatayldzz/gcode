//! At the foot of the thread column: how much of their 5-hour and weekly limits the assistants in use have taken.

use super::*;
use crate::{agent_accounts::read_usage, assistants::enabled, components::usage_meter};
use std::time::Duration;
use ws_conversation::Usage;

/// How long after a window opens the first question is asked, so that opening is not slowed by it.
const FIRST: Duration = Duration::from_secs(3);

/// How long between two questions to the assistants.
const ROUND: Duration = Duration::from_secs(300);

impl Workspace {
  /// Asks each assistant that can say for the usage of the account new conversations use, now and every few minutes. Turned off
  /// with the update checks, and in the simulator, so that neither starts a program by itself.
  pub(super) fn watch_usage(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(FIRST).await;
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

  /// The meters, one group for each assistant that has an answer; `None` while none has.
  pub(super) fn render_usage_foot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let palette = colors(cx);
    let agents = &self.settings.read(cx).preferences.agents;
    let groups: Vec<Div> = enabled(agents)
      .into_iter()
      .filter_map(|assistant| {
        let usage: &Usage = self.usage.get(&assistant.id)?;
        let meters = [("5h", usage.limits.five_hours, &usage.five_hours_resets), ("1w", usage.limits.week, &usage.week_resets)];
        let meters: Vec<Div> = meters
          .into_iter()
          .filter_map(|(title, limit, resets)| {
            let limit = limit?;
            let note =
              resets.as_ref().map(|at| format!("resets {at}")).or_else(|| (limit.resets_at > 0).then(|| crate::chat::remaining(limit.resets_at)));
            Some(usage_meter(title, limit.used, note, cx).flex_1())
          })
          .collect();
        let logo = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string());
        (!meters.is_empty()).then(|| {
          v_flex()
            .gap_1p5()
            .child(
              h_flex()
                .gap_1p5()
                .items_center()
                .child(Icon::empty().path(logo).size_3p5().text_color(palette.text_secondary))
                .child(div().text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM).child(assistant.name)),
            )
            .child(h_flex().gap_3().items_start().children(meters))
        })
      })
      .collect();
    (!groups.is_empty())
      .then(|| v_flex().flex_none().px_3().py_2p5().gap_3().border_t_1().border_color(palette.border).children(groups).into_any_element())
  }
}
