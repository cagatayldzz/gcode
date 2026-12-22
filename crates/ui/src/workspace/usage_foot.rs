//! At the foot of the thread column: how much of their 5-hour and weekly limits the assistants in use have taken.

use super::*;
use crate::{agent_accounts::read_usage, assistants::enabled};
use gpui_kit::component::tooltip::Tooltip;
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

  /// The limits, a small block for each assistant that has an answer: its name, and a thin line for each limit. When they start
  /// again is told on hover, so that the column stays quiet. `None` while no assistant has answered.
  pub(super) fn render_usage_foot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let palette = colors(cx);
    let agents = &self.settings.read(cx).preferences.agents;
    let blocks: Vec<AnyElement> = enabled(agents)
      .into_iter()
      .filter_map(|assistant| {
        let usage: &Usage = self.usage.get(&assistant.id)?;
        let limits = [("5h", usage.limits.five_hours, &usage.five_hours_resets), ("1w", usage.limits.week, &usage.week_resets)];
        let mut lines = Vec::new();
        let mut told = Vec::new();
        for (title, limit, resets) in limits {
          let Some(limit) = limit else { continue };
          let again =
            resets.as_ref().map(|at| format!("resets {at}")).or_else(|| (limit.resets_at > 0).then(|| crate::chat::remaining(limit.resets_at)));
          told.extend(again.map(|again| format!("{title}: {again}")));
          lines.push(limit_line(title, limit.used, cx));
        }
        let logo = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string());
        let hint = SharedString::from(told.join("  ·  "));
        (!lines.is_empty()).then(|| {
          v_flex()
            .id(SharedString::from(format!("usage-{}", assistant.id)))
            .px_2()
            .py_1()
            .gap_0p5()
            .rounded_md()
            .hover(|block| block.bg(palette.hover))
            .when(!hint.is_empty(), |block| block.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx)))
            .child(
              h_flex()
                .gap_1p5()
                .items_center()
                .text_size(FONT_SIZE_SM)
                .text_color(palette.text_secondary)
                .child(Icon::empty().path(logo).size_3())
                .child(assistant.name),
            )
            .children(lines)
            .into_any_element()
        })
      })
      .collect();
    (!blocks.is_empty())
      .then(|| v_flex().flex_none().px_1().py_1p5().gap_1().border_t_1().border_color(palette.border).children(blocks).into_any_element())
  }
}

/// One limit on one line: its span, a thin bar that warns as it fills, and the share used.
fn limit_line(title: &'static str, used: f64, cx: &App) -> Div {
  let palette = colors(cx);
  let share = used.clamp(0., 1.) as f32;
  // Quiet until it matters.
  let tint = match share {
    share if share >= 0.85 => cx.theme().danger,
    share if share >= 0.6 => cx.theme().warning,
    _ => cx.theme().primary.opacity(0.7),
  };
  h_flex()
    .gap_2()
    .items_center()
    .text_size(FONT_SIZE_SM)
    .text_color(palette.text_secondary)
    .child(div().w_5().flex_none().child(title))
    .child(
      div().flex_1().h_1().rounded_full().overflow_hidden().bg(palette.surface_alt).child(div().h_full().w(relative(share)).rounded_full().bg(tint)),
    )
    .child(h_flex().w_9().flex_none().justify_end().child(format!("{}%", (used * 100.).round())))
}
