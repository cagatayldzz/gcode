//! Asking the assistants how much of their limits is taken, choosing the account the app uses, and making the Usage settings page.

use super::*;
use crate::{
  account_names,
  agent_accounts::{read_status, read_usage, Key},
  assistants::enabled,
  chat::Chat,
  usage_window::Answer,
};
use std::{collections::HashSet, time::Duration};
use ws_conversation::{Limits, Usage, UsageRefresh, USAGE_BUSY_AGE, USAGE_IDLE_AGE};

/// How long after a window opens the first question is asked, so that opening is not slowed by it.
pub(super) const FIRST: Duration = Duration::from_secs(3);

/// What is known about each account, one record for every window: who asks it, and what it last said (`None` when it never
/// answered).
#[derive(Default)]
pub(crate) struct UsageBoard {
  known: HashMap<Key, (UsageRefresh, Option<Usage>)>,
  /// The accounts a turn ended on while a question was out, whose answer may not count that turn.
  again: HashSet<Key>,
}

// Kept by the application, not by a window.
impl Global for UsageBoard {}

// Asking an account once for all who want to know.
impl UsageBoard {
  /// Whether the caller is to ask about `key` now; see [`UsageRefresh::claim`].
  pub(crate) fn claim(key: &Key, age: Duration, forced: bool, cx: &mut App) -> bool {
    // The executor's clock, which is the one the rounds are timed by.
    let now = cx.background_executor().now();
    cx.default_global::<Self>().known.entry(key.clone()).or_default().0.claim(now, age, forced)
  }

  /// Keeps the answer to a claimed question and redraws the windows. No answer leaves the last one standing.
  pub(crate) fn settle(key: Key, answer: Option<Usage>, cx: &mut App) {
    let (refresh, known) = cx.default_global::<Self>().known.entry(key).or_default();
    refresh.answered(answer.as_ref());
    if answer.is_some() {
      *known = answer;
    }
    cx.refresh_windows();
  }

  /// Notes that `key` is to be asked once more when the question now out is answered; nothing without one.
  fn ask_again_after(key: &Key, cx: &mut App) {
    let board = cx.default_global::<Self>();
    if board.known.get(key).is_some_and(|(refresh, _)| refresh.is_asking()) {
      board.again.insert(key.clone());
    }
  }

  /// The last answer about `key`. The outer `None` means it has not been asked and answered yet, the inner one that it gave
  /// nothing.
  pub(crate) fn answer(key: &Key, cx: &App) -> Option<Option<Usage>> {
    let (refresh, known) = cx.try_global::<Self>()?.known.get(key)?;
    (known.is_some() || refresh.has_closed()).then(|| known.clone())
  }
}

/// A question about one account: whose it is, the program to start, and the variable and folder that point it at the sign-in.
type Question = (Key, String, String, Option<PathBuf>);

impl Workspace {
  /// Asks each assistant that can say for the usage of the account new conversations use, once, shortly after the window opens.
  /// After that conversations bring the figures up to date, so nothing is asked on a timer.
  pub(super) fn watch_usage(first: Duration, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(first).await;
      let _ = this.update(cx, |this, cx| {
        let asked = this.usage_questions(false, cx);
        // Another window may have just asked, which then serves this one too.
        this.ask_by_itself(asked, USAGE_IDLE_AGE, false, cx);
      });
    })
  }

  /// Brings the figures of the account that holds `chat` up to date as one of its turns begins or ends. An ending turn has just
  /// spent from the limits, so it asks however new the last answer is; a beginning one accepts a recent answer.
  pub(super) fn usage_at_turn(&mut self, chat: &Entity<Chat>, ended: bool, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let held: Key = (conversation.assistant.clone(), conversation.account.clone());
    let mut asked = self.usage_questions(true, cx);
    asked.retain(|(key, ..)| *key == held);
    // A short reply can end before the question of its beginning is answered, which would leave its share uncounted.
    if ended {
      UsageBoard::ask_again_after(&held, cx);
    }
    self.ask_by_itself(asked, USAGE_BUSY_AGE, ended, cx);
  }

  /// Puts the questions nobody asked for on screen, which the switch in Settings turns off.
  fn ask_by_itself(&mut self, asked: Vec<Question>, age: Duration, forced: bool, cx: &mut Context<Self>) {
    if self.settings.read(cx).preferences.check_usage {
      self.ask_if_due(asked, age, forced, cx);
    }
  }

  /// Asks those of `asked` that are due; see [`UsageRefresh::claim`]. Each question has a task of its own, so that a later
  /// request does not cancel one that is still under way.
  fn ask_if_due(&mut self, asked: Vec<Question>, age: Duration, forced: bool, cx: &mut Context<Self>) {
    for question in asked {
      let key = question.0.clone();
      if !UsageBoard::claim(&key, age, forced, cx) {
        continue;
      }
      // The footer names the account, which may not have been read since the window opened.
      self.read_account_names(cx);
      let asked = key.clone();
      let task = cx.spawn(async move |this, cx| {
        Self::ask_usage(this.clone(), vec![question.clone()], cx).await;
        // A turn that ended meanwhile is counted by one more question.
        let _ = this.update(cx, |this, cx| {
          if cx.default_global::<UsageBoard>().again.remove(&asked) {
            this.ask_by_itself(vec![question], age, true, cx);
          }
        });
      });
      self._usage_asks.insert(key, task);
    }
  }

  /// Puts the questions that were claimed and keeps each answer as it arrives.
  async fn ask_usage(this: WeakEntity<Self>, asked: Vec<Question>, cx: &mut AsyncApp) {
    // All are asked at once, so that one that is slow to answer does not hold the others up.
    let questions: Vec<Task<()>> = asked
      .into_iter()
      .map(|(key, program, variable, folder)| {
        cx.spawn(async move |cx| {
          let agent = key.0.clone();
          let answer = cx.background_executor().spawn(async move { read_usage(&agent, &program, &variable, folder) }).await;
          cx.update(|cx| UsageBoard::settle(key, answer, cx));
        })
      })
      .collect();
    for question in questions {
      question.await;
    }
    // With the new figures in, also those another window asked for, the chosen account may be close to its limit.
    let Ok(window) = this.read_with(cx, |this, _| this.window_handle) else { return };
    let _ = window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.check_account_limit(window, cx)));
  }

  /// What is known about one account: the assistant's last answer, together with what a conversation on it was told since.
  pub(super) fn known_usage(&self, key: &Key, cx: &App) -> ws_conversation::Usage {
    let answered = UsageBoard::answer(key, cx).flatten().unwrap_or_default();
    // The time of the report decides whether it or the answer is the newer reading.
    let (reported, reported_at) = self.account_limits(&key.0, key.1.as_deref(), cx);
    answered.with_reported(reported, reported_at, crate::usage_window::now())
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

  /// The agent and the added account chosen for the app. Neither the conversation shown nor the one being written changes it.
  pub(super) fn global_account(&self, cx: &App) -> Option<Key> {
    let (assistant, account) = crate::assistants::chosen(&self.settings.read(cx).preferences.agents)?;
    Some((assistant.id, account))
  }

  /// The agent and the added account a new conversation starts on: those chosen in the one being written, else the global ones.
  pub(crate) fn new_conversation_account(&self, cx: &App) -> Option<Key> {
    let Some(composer) = &self.composer else { return self.global_account(cx) };
    let agents = &self.settings.read(cx).preferences.agents;
    let account = super::composer::composer_account(composer, agents, &composer.assistant);
    Some((composer.assistant.clone(), account.map(|account| account.id.clone())))
  }

  /// Keeps `agent` and `account` as the choice for the whole app.
  pub(crate) fn choose_for_app(&mut self, agent: String, account: Option<String>, cx: &mut Context<Self>) {
    let store = crate::settings::Store(self.settings.clone());
    crate::agent_accounts::use_for_new(&store, agent.clone(), account, cx);
    crate::agent_settings::update_agents(&store, cx, |agents| agents.default_agent = agent.clone());
  }

  /// Chooses `account` of `agent` for the app, as picked on the Usage page. A conversation being written moves to it too;
  /// conversations already held move with the next message the user sends in them.
  pub(crate) fn use_account(&mut self, agent: String, account: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    self.choose_for_app(agent.clone(), account, cx);
    // Choosing an account for the app is for the conversations already held too, also one that was started on its own.
    for chat in self.chats.clone() {
      chat.update(cx, |chat, cx| chat.release_choice(cx));
    }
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

  /// The sign-ins the usage figures tell about, one for each account of each assistant that can be asked.
  pub(super) fn usage_assistants(&self, cx: &App) -> Vec<crate::usage_window::Assistant> {
    let agents = &self.settings.read(cx).preferences.agents;
    let assistants = enabled(agents).into_iter().filter_map(|assistant| {
      let provider = ws_conversation::provider(&assistant.id)?;
      let agent = ws_conversation::Agent(provider.id());
      let icon: SharedString = assistant.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string()).into();
      let name: SharedString = assistant.name.clone().into();
      // One entry for each sign-in; an agent with only its own needs no name to be told apart.
      let labels = account_names::labels(agents, &assistant.id, cx);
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
    assistants.flatten().collect()
  }

  /// The assistant's session id and the title of each conversation that has both, to name sessions in the usage figures.
  pub(crate) fn session_titles(&self, cx: &App) -> Vec<(String, SharedString)> {
    self
      .chats
      .iter()
      .flat_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let title = (!conversation.title.is_empty()).then(|| SharedString::from(conversation.title.clone()));
        let sessions = conversation.session.iter().chain(&conversation.past_sessions).filter(|session| !session.is_empty());
        let named: Vec<(String, SharedString)> =
          title.into_iter().flat_map(|title| sessions.clone().map(move |session| (session.clone(), title.clone()))).collect();
        named
      })
      .collect()
  }

  /// The folders whose session logs are counted, each with the added account it belongs to: the agents' own first, then those
  /// of the added accounts.
  pub(super) fn usage_homes(&self, cx: &App) -> Vec<(ws_conversation::Agent, Option<String>, PathBuf)> {
    // A simulated run shows no real history.
    if ws_simulations::is_active(cx) {
      return Vec::new();
    }
    // The logs are beside each sign-in.
    let own = crate::usage_window::own_homes().into_iter().map(|(agent, home)| (agent, None, home));
    let added = self.settings.read(cx).preferences.agents.accounts.iter().filter_map(|account| {
      let provider = ws_conversation::provider(&account.agent)?;
      Some((ws_conversation::Agent(provider.id()), Some(account.id.clone()), account.folder()))
    });
    own.chain(added).collect()
  }

  /// Makes the view of the Usage settings page: the limits, and what the session logs of this computer say was used.
  pub(crate) fn usage_view(&mut self, cx: &mut Context<Self>) -> Entity<crate::usage_window::UsageView> {
    // The accounts are told apart by their names, which may not have been read since the window opened.
    self.read_account_names(cx);
    let assistants = self.usage_assistants(cx);
    let homes = self.usage_homes(cx).into_iter().map(|(agent, _, home)| (agent, home)).collect();
    let logs = self.usage_logs.clone();
    let workspace = cx.entity();
    // Showing the page is a request for the figures: every account is asked, also with the questions by itself turned off.
    self.refresh_usage(cx);
    let limits = self.usage_answers(cx);
    let sign_ins = self.sign_ins(cx);
    cx.new(|cx| crate::usage_window::UsageView::new(workspace, assistants, limits, sign_ins, homes, logs, cx))
  }

  /// Asks, off the interface thread, whether each account of each assistant is signed in. An assistant that is not installed
  /// cannot answer and so counts as not signed in.
  pub(crate) fn sign_ins(&self, cx: &App) -> Vec<(Key, Task<bool>)> {
    let preferences = &self.settings.read(cx).preferences;
    enabled(&preferences.agents)
      .into_iter()
      .filter_map(|assistant| Some((assistant.account.clone()?, assistant)))
      .flat_map(|(commands, assistant)| {
        let added = preferences.agents.accounts.iter().filter(|account| account.agent == assistant.id).map(Some);
        let asked = std::iter::once(None).chain(added).map(|account| {
          let (id, folder) = (account.map(|account| account.id.clone()), account.map(ws_storage::AgentAccount::folder));
          let (program, commands) = (assistant.program.clone(), commands.clone());
          let work = cx.background_executor().spawn(async move { read_status(&program, &commands, folder).is_some_and(|status| status.signed_in) });
          ((assistant.id.clone(), id), work)
        });
        asked.collect::<Vec<_>>()
      })
      .collect()
  }

  /// Asks for the limits of every account again now, as showing the Usage page and its refresh button do.
  pub(crate) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
    let asked = self.usage_questions(true, cx);
    self.ask_if_due(asked, USAGE_IDLE_AGE, true, cx);
  }

  /// Asks only about the accounts whose last answer has aged, as opening the meter's popover does: opening it again and again
  /// starts no new questions.
  pub(super) fn refresh_old_usage(&mut self, cx: &mut Context<Self>) {
    let asked = self.usage_questions(true, cx);
    self.ask_if_due(asked, USAGE_IDLE_AGE, false, cx);
  }

  /// What is known about the limits of each account of each assistant that can be asked.
  pub(crate) fn usage_answers(&self, cx: &App) -> HashMap<Key, Answer> {
    let now = crate::usage_window::now();
    let questions = self.usage_questions(true, cx).into_iter();
    let answers = questions.map(|(key, ..)| {
      let answered = UsageBoard::answer(&key, cx);
      // The time of the report decides whether it or the answer is the newer reading.
      let (reported, reported_at) = self.account_limits(&key.0, key.1.as_deref(), cx);
      let known = answered.clone().flatten().unwrap_or_default();
      let usage = known.with_reported(reported, reported_at, now);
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
