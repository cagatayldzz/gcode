//! The usage row under the search field of the thread column, and asking the assistants how much of their limits is taken.

use super::*;
use crate::strings::tr;
use crate::{
  account_names::{masked, masked_label, told_apart},
  agent_accounts::{read_usage, Key},
  assistants::enabled,
  components::{LARGE_MODAL_HEIGHT_SHARE, LARGE_MODAL_MAX_REMS, LARGE_MODAL_WIDTH_SHARE},
  usage_window::{limit_bar, passed_share, Answer, FIVE_HOURS, WEEK},
};
use std::time::Duration;
use ws_conversation::{Limit, Limits};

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
            // The card names the account, which may not have been read since the window opened.
            this.read_account_names(cx);
            // The conversation shown can be on another account than new ones use, and the card tells about that one.
            let shown = this.active_account(cx);
            let agents = &this.settings.read(cx).preferences.agents;
            let selected = |key: &Key| agents.selected_account(&key.0).map(|account| account.id.as_str()) == key.1.as_deref();
            this.usage_questions(true, cx).into_iter().filter(|(key, ..)| selected(key) || shown.as_ref() == Some(key)).collect()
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
      .filter(|assistant| ws_conversation::provider(&assistant.id).is_some())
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

  /// The agent and the added account in use: those of the conversation shown, else of the one being written, else the ones a new
  /// conversation would start with.
  fn active_account(&self, cx: &App) -> Option<Key> {
    if let Some(chat) = &self.shown_chat {
      let conversation = &chat.read(cx).conversation;
      return Some((conversation.assistant.clone(), conversation.account.clone()));
    }
    self.new_conversation_account(cx)
  }

  /// The agent and the added account a new conversation starts on: those chosen in the one being written, else the defaults.
  pub(crate) fn new_conversation_account(&self, cx: &App) -> Option<Key> {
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

  /// What the card and the window call each sign-in of an assistant, its own first. People are shown by their masked name, as in
  /// the box of a new conversation.
  fn account_labels(&self, agent: &str, cx: &App) -> Vec<(Option<String>, String)> {
    let added = self.settings.read(cx).preferences.agents.accounts.iter().filter(|account| account.agent == agent);
    let accounts = std::iter::once((None, tr("commonBuiltIn"))).chain(added.map(|account| (Some(account.id.clone()), account.name.as_str())));
    let (ids, labels): (Vec<_>, Vec<_>) = accounts
      .map(|(id, label)| {
        let person = self.account_names.get(&(agent.to_string(), id.clone()));
        (id, person.map_or_else(|| masked_label(label), |person| masked(person)))
      })
      .unzip();
    ids.into_iter().zip(told_apart(labels)).collect()
  }

  /// The row under the search field: which account is in use and how much of its 5-hour and weekly limits is taken. It is as tall
  /// as the search field, the times the limits start over are under the pointer, and a click opens the usage window.
  pub(super) fn render_usage_card(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let now = crate::usage_window::now();
    let active = self.active_account(cx);
    let agents = &self.settings.read(cx).preferences.agents;
    let assistant = active.as_ref().and_then(|key| enabled(agents).into_iter().find(|assistant| assistant.id == key.0));
    let name: SharedString = assistant.as_ref().map_or_else(|| tr("usageButtonUsage").into(), |assistant| assistant.name.clone().into());
    let icon: SharedString = assistant.and_then(|assistant| assistant.icon.clone()).map_or_else(|| "icons/gauge.svg".into(), Into::into);
    // Which account, when the assistant has more than one to be told apart.
    let account = active.as_ref().and_then(|key| {
      let labels = self.account_labels(&key.0, cx);
      (labels.len() > 1).then(|| labels.into_iter().find(|(id, _)| *id == key.1)).flatten().map(|(_, label)| label)
    });
    // Answers are kept by account, so one about another account is never taken for this one's.
    let usage = active.map(|key| {
      let answered = self.usage.get(&key).cloned().flatten().unwrap_or_default();
      // The time of the report decides whether it or the answer is the newer reading.
      let (reported, reported_at) = self.account_limits(&key.0, key.1.as_deref(), cx);
      answered.with_reported(reported, reported_at, now)
    });
    let usage = usage.unwrap_or_default();
    let windows = [
      (tr("usageButton5h"), FIVE_HOURS, usage.limits.five_hours, usage.five_hours_resets.as_deref()),
      (tr("usageButton1w"), WEEK, usage.limits.week, usage.week_resets.as_deref()),
    ];
    // The same facts as one line, for the tooltip, a screen reader and the tests.
    let mut said = vec![name.to_string()];
    said.extend(account.clone());
    let rows = windows.map(|(title, length, limit, words): (&'static str, u64, Option<Limit>, Option<&str>)| {
      let share = limit.map_or(0., |limit| limit.used.clamp(0., 1.) as f32);
      let percent = limit.map_or_else(|| "—".to_string(), |limit| format!("{}%", limit.percent()));
      // Claude Code may say only in words when a window starts over.
      let again = limit
        .and_then(|limit| (limit.resets_at > 0).then_some(limit.resets_at).or_else(|| words.and_then(|text| ws_conversation::reset_time(text, now))));
      // The row shows no words about it, as the mark on the bar tells the pace.
      let resets = again.map(crate::chat::remaining);
      said.push([Some(format!("{title} {percent}")), resets].into_iter().flatten().collect::<Vec<_>>().join(", "));
      let tint = match share {
        share if share >= 0.85 => cx.theme().danger,
        share if share >= 0.6 => cx.theme().warning,
        _ => cx.theme().primary,
      };
      h_flex()
        .flex_none()
        .gap_1()
        .items_center()
        .child(div().text_color(muted).child(title))
        // The same mark as in the usage window, so that the pace shows without opening it.
        .child(h_flex().w_8().child(limit_bar(share, passed_share(again, length, now), tint, palette.border, cx)))
        .child(div().child(percent))
    });
    let said = SharedString::from(said.join(" · "));
    let detail = said.clone();
    let card = h_flex()
      .id("usage-open")
      .h_8()
      .px_2p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .cursor_pointer()
      .hover(|card| card.bg(palette.hover))
      .text_size(crate::theme::FONT_SIZE_SM)
      .child(Icon::empty().path(icon).size_3p5().flex_none().text_color(muted))
      // The icon tells the agent, so the words name the account where there is more than one.
      .child(div().flex_1().min_w_0().truncate().child(account.map_or(name, SharedString::from)))
      .children(rows)
      .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx));
    // A plain element tells neither a screen reader nor the tests about itself unless it is asked to.
    card
      .test_support()
      .role(gpui_kit::accesskit::Role::Button)
      .aria_label(tr("usageButtonUsage"))
      .aria_value(said)
      .on_click(cx.listener(|this, _, window, cx| this.show_usage(window, cx)))
  }

  /// Makes `account` of `agent` the one new conversations start on, as picked in the usage window. A conversation being written
  /// moves to it too; conversations already held stay on their own.
  pub(crate) fn use_account(&mut self, agent: String, account: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    let store = crate::settings::Store(self.settings.clone());
    crate::agent_accounts::use_for_new(&store, agent.clone(), account, cx);
    crate::agent_settings::update_agents(&store, cx, |agents| agents.default_agent = agent.clone());
    if let Some(composer) = &mut self.composer {
      // An account picked in the box would otherwise stand over the choice made here.
      composer.account = None;
      // Choosing the model it already has would reset it, so only another agent is applied.
      if composer.assistant != agent {
        self.composer_action(crate::model_card::CardAction::Model { agent, name: None }, window, cx);
      } else {
        self.keep_draft(cx);
      }
    }
    cx.notify();
  }

  /// Opens the usage window: the limits, and what the session logs of this computer say was used.
  fn show_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let agents = &self.settings.read(cx).preferences.agents;
    let assistants = enabled(agents).into_iter().filter_map(|assistant| {
      let provider = ws_conversation::provider(&assistant.id)?;
      let agent = ws_conversation::Agent(provider.id());
      let icon: SharedString = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string()).into();
      let name: SharedString = assistant.name.clone().into();
      // One entry for each sign-in; an agent with only its own needs no name to be told apart.
      let labels = self.account_labels(&assistant.id, cx);
      let several = labels.len() > 1;
      let entries = labels.into_iter().map(move |(account, label)| crate::usage_window::Assistant {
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
      let Some(provider) = ws_conversation::provider(&account.agent) else { continue };
      homes.push((ws_conversation::Agent(provider.id()), account.folder()));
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
    window.open_dialog(cx, move |dialog, window, _| {
      // As large as the settings window; measured on every frame, so that it follows the window when that is resized.
      let viewport = window.viewport_size();
      let width = (viewport.width * LARGE_MODAL_WIDTH_SHARE).min(window.rem_size() * LARGE_MODAL_MAX_REMS);
      let view = view.clone();
      // The content builder, not a child: a child lies in a scrolling body, where the view could not fill the height and keep its
      // toolbar in place.
      dialog
        .centered_modal()
        .title(tr("usageButtonUsage"))
        .width(width)
        .h(viewport.height * LARGE_MODAL_HEIGHT_SHARE)
        .p_5()
        .content(move |content, _, _| content.min_h_0().child(view.clone()))
    });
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
      // The time of the report decides whether it or the answer is the newer reading.
      let (reported, reported_at) = self.account_limits(&key.0, key.1.as_deref(), cx);
      let usage = answered.cloned().flatten().unwrap_or_default().with_reported(reported, reported_at, now);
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
