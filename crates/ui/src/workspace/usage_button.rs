//! The usage button in the toolbar of the thread column, and asking the assistants how much of their limits is taken.

use super::*;
use crate::{
  account_names::{masked, masked_label, told_apart},
  agent_accounts::{read_usage, Key},
  assistants::enabled,
  usage_window::Answer,
};
use std::time::Duration;
use ws_conversation::{Limit, LimitAlert, Limits};

/// How long after a window opens the first question is asked, so that opening is not slowed by it.
pub(super) const FIRST: Duration = Duration::from_secs(3);

/// How long between two questions to the assistants.
const ROUND: Duration = Duration::from_secs(300);

/// A question about one account: whose it is, the program to start, and the variable and folder that point it at the sign-in.
type Question = (Key, String, String, Option<PathBuf>);

impl Workspace {
  /// Asks each assistant that can say for the usage of the account new conversations use, now and every few minutes. Turned off
  /// with the update checks, and in the simulator, so that neither starts a program by itself.
  pub(super) fn watch_usage(first: Duration, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(first).await;
      loop {
        // Read again each round: the accounts, the assistants in use and the setting change in Settings.
        let Ok(asked) = this.update(cx, |this, cx| {
          let by_itself = this.settings.read(cx).preferences.check_updates;
          if by_itself {
            this.usage_questions(false, cx)
          } else {
            Vec::new()
          }
        }) else {
          break;
        };
        Self::ask_usage(this.clone(), asked, cx).await;
        cx.background_executor().timer(ROUND).await;
      }
    })
  }

  /// Puts the questions and keeps each answer as it arrives.
  async fn ask_usage(this: WeakEntity<Self>, asked: Vec<Question>, cx: &mut AsyncApp) {
    // All are asked at once, so that one that is slow to answer does not hold the others up.
    let questions: Vec<Task<()>> = asked
      .into_iter()
      .map(|(key, program, variable, folder)| {
        let this = this.clone();
        cx.spawn(async move |cx| {
          let agent = key.0.clone();
          let answer = cx.background_executor().spawn(async move { read_usage(&agent, &program, &variable, folder) }).await;
          let _ = this.update(cx, |this, cx| {
            // A question that got no answer leaves the last one standing.
            let known = this.usage.entry(key).or_default();
            if answer.is_some() {
              *known = answer;
            }
            cx.notify();
          });
        })
      })
      .collect();
    for question in questions {
      question.await;
    }
  }

  /// What to ask: the assistant with an account, its program, and where the sign-in of that account is. With `every`, all the
  /// accounts of each assistant, its own sign-in first; else only the one new conversations use.
  fn usage_questions(&self, every: bool, cx: &App) -> Vec<Question> {
    let preferences = &self.settings.read(cx).preferences;
    if ws_simulations::is_active(cx) {
      return Vec::new();
    }
    enabled(&preferences.agents)
      .into_iter()
      .filter(|assistant| matches!(assistant.id.as_str(), "claude" | "codex"))
      .filter_map(|assistant| {
        let variable = assistant.account.as_ref()?.variable.clone();
        let accounts = if every {
          let added = preferences.agents.accounts.iter().filter(|account| account.agent == assistant.id).map(Some);
          std::iter::once(None).chain(added).collect()
        } else {
          vec![preferences.agents.selected_account(&assistant.id)]
        };
        let questions = accounts.into_iter().map(move |account| {
          let (id, folder) = (account.map(|account| account.id.clone()), account.map(ws_storage::AgentAccount::folder));
          ((assistant.id.clone(), id), assistant.program.clone(), variable.clone(), folder)
        });
        Some(questions.collect::<Vec<_>>())
      })
      .flatten()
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
  fn active_account(&self, cx: &App) -> Option<Key> {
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
    let key = self.active_account(cx)?;
    let reported = self.account_limits(&key.0, key.1.as_deref(), cx);
    // Answers are kept by account, so one about another account is never taken for this one's.
    let answered = self.usage.get(&key).cloned().flatten().unwrap_or_default();
    answered.with_reported(reported, crate::usage_window::now()).limits.five_hours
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
      let icon: SharedString = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string()).into();
      let name: SharedString = assistant.name.clone().into();
      // One entry for each sign-in. People are shown by their masked name, as in the box of a new conversation; an agent with
      // only its own sign-in needs no name to be told apart.
      let added: Vec<_> = agents.accounts.iter().filter(|account| account.agent == assistant.id).collect();
      let accounts = std::iter::once((None, "Built-in")).chain(added.iter().map(|account| (Some(account.id.clone()), account.name.as_str())));
      let (ids, labels): (Vec<_>, Vec<_>) = accounts
        .map(|(id, label)| {
          let person = self.account_names.get(&(assistant.id.clone(), id.clone()));
          (id, person.map_or_else(|| masked_label(label), |person| masked(person)))
        })
        .unzip();
      let several = !added.is_empty();
      let entries = ids.into_iter().zip(told_apart(labels)).map(move |(account, label)| crate::usage_window::Assistant {
        agent,
        id: assistant.id.clone(),
        account,
        label: several.then(|| label.into()),
        name: name.clone(),
        icon: icon.clone(),
      });
      Some(entries.collect::<Vec<_>>())
    });
    let assistants: Vec<_> = assistants.flatten().collect();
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
    // Opening the window is a request for the figures: every account is asked, also with the questions by itself turned off.
    self.refresh_usage(cx);
    let limits = self.usage_answers(cx);
    let view = cx.new(|cx| crate::usage_window::UsageView::new(workspace, assistants, limits, homes, logs, cx));
    let width = window.rem_size() * 40.;
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("Usage").width(width).p_5().child(view.clone()));
  }

  /// Asks for the limits of every account again now, as opening the window and its refresh button do.
  pub(crate) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
    let asked = self.usage_questions(true, cx);
    self._usage_now = cx.spawn(async move |this, cx| Self::ask_usage(this, asked, cx).await);
  }

  /// What is known about the limits of each account of each assistant that can be asked.
  pub(crate) fn usage_answers(&self, cx: &App) -> HashMap<Key, Answer> {
    let now = crate::usage_window::now();
    let questions = self.usage_questions(true, cx).into_iter();
    let answers = questions.map(|(key, ..)| {
      let answered = self.usage.get(&key);
      let usage = answered.cloned().flatten().unwrap_or_default().with_reported(self.account_limits(&key.0, key.1.as_deref(), cx), now);
      let answer = match (usage.limits == Limits::default(), answered) {
        (false, _) => Answer::Said(usage),
        (true, None) => Answer::Waiting,
        (true, Some(_)) => Answer::Silent,
      };
      (key, answer)
    });
    answers.collect()
  }
}
