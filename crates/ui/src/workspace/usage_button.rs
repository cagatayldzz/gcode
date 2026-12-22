//! The usage button in the toolbar of the thread column, and asking the assistants how much of their limits is taken.

use super::*;
use crate::{agent_accounts::read_usage, assistants::enabled};
use std::time::Duration;
use ws_conversation::{Limit, LimitAlert, Usage};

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

  /// The usage icon beside the new-thread button; the limits and what was used are in the window it opens.
  pub(super) fn render_usage_button(&self, cx: &mut Context<Self>) -> Button {
    let muted = cx.theme().muted_foreground;
    Button::new("usage-open")
      .ghost()
      .small()
      .icon(Icon::empty().path("icons/gauge.svg").text_color(muted))
      .tooltip("Usage")
      .accessibility_label("Usage")
      .on_click(cx.listener(|this, _, window, cx| this.show_usage(window, cx)))
  }

  /// The agent and the added account in use: those of the conversation shown, else of the one being written, else the ones a new
  /// conversation would start with.
  fn active_account(&self, cx: &App) -> Option<crate::agent_accounts::Key> {
    if let Some(chat) = &self.shown_chat {
      let conversation = &chat.read(cx).conversation;
      return Some((conversation.assistant.clone(), conversation.account.clone()));
    }
    let agents = &self.settings.read(cx).preferences.agents;
    if let Some(composer) = &self.composer {
      let account = super::composer::composer_account(composer, agents, &composer.assistant);
      return Some((composer.assistant.clone(), account.map(|account| account.id.clone())));
    }
    let offered = enabled(agents);
    let agent = offered.iter().find(|assistant| assistant.id == agents.default_agent).or_else(|| offered.first())?.id.clone();
    let account = agents.selected_account(&agent).map(|account| account.id.clone());
    Some((agent, account))
  }

  /// How much of its 5-hour limit the active account has used, from what its conversations reported and what the agent last answered.
  fn active_five_hours(&self, cx: &App) -> Option<Limit> {
    let (agent, account) = self.active_account(cx)?;
    let now = crate::usage_window::now();
    let reported = self.account_limits(&agent, account.as_deref(), cx).five_hours;
    // Only the account chosen in Settings is asked, so its answer says nothing about a conversation on another one.
    let selected = self.settings.read(cx).preferences.agents.selected_account(&agent).map(|chosen| chosen.id.as_str());
    let answered = self.usage.get(&agent).filter(|_| selected == account.as_deref()).and_then(|usage| {
      let limit = usage.limits.five_hours?;
      // Claude Code says in words when the window starts over; as a time it can be compared and counted down.
      let said = usage.five_hours_resets.as_deref().and_then(|text| ws_conversation::reset_time(text, now));
      Some(Limit { resets_at: if limit.resets_at > 0 { limit.resets_at } else { said.unwrap_or(0) }, ..limit })
    });
    ws_conversation::current_limit(reported.into_iter().chain(answered), now)
  }

  /// The note between the project filter and the usage button once half of the active agent's 5-hour limit is used. It only informs:
  /// quiet text at first, and from three quarters on a tinted label that also says when the window starts over.
  pub(super) fn render_limit_alert(&self, cx: &App) -> Option<AnyElement> {
    let limit = self.active_five_hours(cx)?;
    let alert = limit.alert()?;
    let used = format!("5h limit {}%", limit.percent());
    let resets = (limit.resets_at > 0).then(|| crate::chat::remaining(limit.resets_at));
    // The whole text is under the pointer, since a narrow column cuts it short.
    let detail = SharedString::from([Some(used.clone()), resets.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · "));
    let label = div().min_w_0().truncate().text_size(crate::theme::FONT_SIZE_SM);
    let label = match alert {
      LimitAlert::Notice => label.id("limit-notice").text_color(cx.theme().muted_foreground).child(used),
      LimitAlert::Warning => {
        let warning = cx.theme().warning;
        label.id("limit-warning").px_2().rounded_md().bg(warning.opacity(0.14)).text_color(warning).child(detail.clone())
      }
    };
    // A plain element tells neither a screen reader nor the tests about itself unless it is asked to.
    let label = label.test_support().role(gpui_kit::accesskit::Role::Label).aria_value(detail.clone());
    let label = label.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx));
    Some(h_flex().flex_1().min_w_0().justify_center().child(label).into_any_element())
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
