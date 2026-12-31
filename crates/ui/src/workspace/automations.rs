//! Running the automations: a look every minute for the ones that are due, and each run as a conversation that starts without
//! taking over the window.

use super::*;
use crate::strings::{tr, trf};
use crate::{
  assistants::{default_mode, enabled, named, unrestricted},
  automations_page::AutomationsPage,
  chat::Chat,
  settings::SettingsModel,
  trust_gate::Permission,
};
use std::{
  sync::OnceLock,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use ws_conversation::{Conversation, Limits};
use ws_storage::{Automation, SchedulerLock};

/// The id of the extension in `extensions/automations` that switches this feature on.
const EXTENSION: &str = "automations";

/// How often the schedule is looked at.
const TICK: Duration = Duration::from_secs(60);

/// Seconds since the epoch.
pub(super) fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// When this run of the app began to look after automations: runs older than that have nobody left to report on them.
fn started_at() -> u64 {
  static STARTED: OnceLock<u64> = OnceLock::new();
  *STARTED.get_or_init(now)
}

/// Takes the right to run the schedule of the model's profile, unless another copy of the app holds it. Returns the time before
/// which running runs have nobody left to report on them, or `None` when the other copy looks after the schedule.
fn hold_schedule(model: &mut SettingsModel) -> Option<u64> {
  if model.scheduler.is_none() {
    // Taken at the first look, this is when the app started; taken over later, the previous holder's runs ended just now.
    let first = started_at();
    let since = if now().saturating_sub(first) < TICK.as_secs() { first } else { now() };
    match SchedulerLock::try_take(&ws_storage::data_dir(), &model.profile.id) {
      Ok(lock) => model.scheduler = lock.map(|lock| (lock, since)),
      Err(error) => ws_activity::error("automations", || format!("the schedule could not be locked: {error}")),
    }
  }
  model.scheduler.as_ref().map(|(_, since)| *since)
}

impl Workspace {
  /// Looks at the schedule every minute for as long as the window is open.
  pub(super) fn watch_automations(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
    // Noted before any window can start a run.
    started_at();
    cx.spawn_in(window, async move |this, cx| {
      // Asked for at once, so that the copy of the app that was opened first is the one that runs the schedule.
      let _ = this.update(cx, |this, cx| this.settings.update(cx, |model, _| hold_schedule(model)));
      loop {
        cx.background_executor().timer(TICK).await;
        if this.update_in(cx, |this, window, cx| this.run_due_automations(window, cx)).is_err() {
          return;
        }
      }
    })
  }

  /// Starts every automation whose time has come. The time is noted first, so that another window of the profile leaves it alone.
  fn run_due_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // A switched-off extension starts nothing; saved automations are kept and a missed time runs once it is on again.
    if !Self::automations_enabled(cx) {
      return;
    }
    let now = now();
    // Only one running copy of the app starts them; the others only show what it does.
    let Some(since) = self.settings.update(cx, |model, _| hold_schedule(model)) else { return };
    // What the other copies changed is read before anything is claimed, so that their runs and edits count.
    self.settings.update(cx, |model, cx| {
      if model.file.refresh(&mut model.preferences) {
        cx.notify();
      }
    });
    // Conversations at work here, whose runs must not be taken for ones a closed app left behind.
    let open: std::collections::HashSet<String> = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.working || !conversation.waiting.is_empty())
      .map(|conversation| conversation.id.clone())
      .collect();
    let mut due = Vec::new();
    let path = self.settings.read(cx).profile.preferences_path();
    // The windows of a profile share one model and take turns on one thread, so a time claimed here is claimed for all of them.
    self.settings.update(cx, |model, cx| {
      // One that another running copy of the app deleted must not start here.
      let held = model.preferences.agents.automations.len();
      if held > 0 {
        model.preferences.adopt_deleted_automations(&path);
      }
      let mut changed = model.preferences.agents.automations.len() != held;
      for automation in &mut model.preferences.agents.automations {
        // A run whose conversation is open here is still going, whenever it started.
        changed |= automation.interrupt_runs_except(since, |conversation| open.contains(conversation));
        // A skipped time moves the schedule without a run, which has to be saved all the same.
        let last = automation.last_run;
        if automation.claim(now) {
          due.push(automation.clone());
        }
        changed |= automation.last_run != last || due.last().is_some_and(|claimed| claimed.id == automation.id);
      }
      if changed {
        cx.notify();
      }
    });
    self.finish_abandoned_group_runs(cx);
    for automation in due {
      // A run that cannot start is noted in its history and said on screen.
      let _ = self.run_automation(automation, false, window, cx);
    }
  }

  /// Names the conversation of a run by the title its reply gave. Until then it goes by the automation's name, which every run
  /// shares; a title that is anything else is left as it is.
  pub(super) fn name_automation_run(&mut self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let automations = &self.settings.read(cx).preferences.agents.automations;
    let unnamed = automations.iter().any(|automation| automation.id == conversation.automation && automation.name == conversation.title);
    if !unnamed {
      return;
    }
    let Some(title) = crate::automation_claims::given_title(&conversation.items) else { return };
    chat.update(cx, |chat, cx| {
      chat.conversation.title = title;
      chat.changed(cx);
    });
  }

  /// Records how the run of the conversation of `chat` ended, if one was going. A run that named groups of issues first opens
  /// their conversations and lasts until those have finished too. A turn that ends on a notice failed.
  pub(super) fn end_automation_run(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    // The end of a group's conversation is a step towards the end of the run that opened it.
    let opener = conversation.started_by.clone().filter(|_| !conversation.automation.is_empty());
    let root = opener.clone().unwrap_or_else(|| conversation.id.clone());
    if opener.is_none() {
      self.open_group_conversations(chat, window, cx);
    }
    self.finish_group_run(&root, cx);
  }

  /// Changes the saved automation `id`, when it is one: a ready-made one run on the spot is not saved.
  fn note_run(&mut self, id: &str, cx: &mut Context<Self>, note: impl FnOnce(&mut Automation)) {
    self.settings.update(cx, |model, cx| {
      if let Some(automation) = model.preferences.agents.automations.iter_mut().find(|automation| automation.id == id) {
        note(automation);
        cx.notify();
      }
    });
  }

  /// The settings of this window's profile, which hold its automations.
  pub(crate) fn settings_model(&self) -> Entity<crate::settings::SettingsModel> {
    self.settings.clone()
  }

  /// The projects an automation can work in, with their names.
  pub(crate) fn automation_projects(&self) -> Vec<(PathBuf, String)> {
    self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect()
  }

  /// The open project.
  pub(crate) fn active_project(&self) -> Option<PathBuf> {
    self.projects.active.clone()
  }

  /// Whether the Automations extension is switched on.
  pub(super) fn automations_enabled(cx: &App) -> bool {
    crate::extensions::is_active(EXTENSION, cx)
  }

  /// Whether a saved automation started the conversation, whose waiting the Automations button then counts. With the extension
  /// switched off or the automation deleted there is no such button, so it counts like any other thread.
  pub(super) fn is_automation_run(&self, conversation: &Conversation, cx: &App) -> bool {
    Self::automations_enabled(cx)
      && self.settings.read(cx).preferences.agents.automations.iter().any(|automation| {
        // The runs also tell conversations saved before they named their automation.
        automation.id == conversation.automation || automation.runs.iter().any(|run| run.conversation == conversation.id)
      })
  }

  /// The conversations the automation `id` started that are still there and not archived, as their ids and when they began, the
  /// newest first.
  pub(crate) fn automation_conversations(&self, id: &str, cx: &App) -> Vec<(String, u64)> {
    let mut found: Vec<(String, u64)> = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| !conversation.archived && conversation.automation == id)
      .map(|conversation| (conversation.id.clone(), conversation.started()))
      .collect();
    found.sort_by_key(|(_, started)| std::cmp::Reverse(*started));
    found
  }

  /// The name of the conversation with this id, while it is still there.
  pub(crate) fn conversation_title(&self, id: &str, cx: &App) -> Option<String> {
    let chat = self.chats.iter().find(|chat| chat.read(cx).conversation.id == id)?;
    Some(chat.read(cx).conversation.title.clone()).filter(|title| !title.is_empty())
  }

  /// The issues the run in this conversation and the group conversations it opened solved, and those they took and have not
  /// solved; none for conversations that are gone.
  pub(crate) fn conversation_issues(&self, id: &str, cx: &App) -> (std::collections::BTreeSet<u64>, std::collections::BTreeSet<u64>) {
    let (mut solved, mut unsolved) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    let family = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.id == id || (!conversation.automation.is_empty() && conversation.started_by.as_deref() == Some(id)));
    for conversation in family {
      let (done, open) = crate::automation_claims::run_issues(&conversation.items);
      solved.extend(done);
      unsolved.extend(open);
    }
    unsolved.retain(|number| !solved.contains(number));
    (solved, unsolved)
  }

  /// Whether the conversation with this id can still be opened.
  pub(crate) fn has_conversation(&self, id: &str, cx: &App) -> bool {
    self.chats.iter().any(|chat| chat.read(cx).conversation.id == id)
  }

  /// The conversation in the panel of the Automations page, while that page is on screen.
  pub(crate) fn panel_chat(&self) -> Option<Entity<Chat>> {
    let visible = self.automations_open && self.shown_chat.is_none() && self.composer.is_none();
    self.run_panel.clone().filter(|chat| visible && self.chats.contains(chat))
  }

  /// Shows the conversation of a run in the panel at the right of the Automations page, on its newest message.
  pub(crate) fn peek_automation_run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(chat) = self.chats.iter().find(|chat| chat.read(cx).conversation.id == id).cloned() else { return };
    // Its assistant is now among the last to be ended for the limit on idle ones, as for one opened in full.
    crate::warm_sessions::visited(&chat.downgrade(), cx);
    chat.update(cx, |chat, cx| {
      chat.embedded = true;
      chat.stick_to_end();
      cx.notify();
    });
    self.run_panel = Some(chat);
    self.see_shown_chat(window, cx);
    cx.notify();
  }

  /// Closes the panel of the Automations page.
  pub(crate) fn close_run_panel(&mut self, cx: &mut Context<Self>) {
    self.run_panel = None;
    cx.notify();
  }

  /// Opens the conversation of a run over the whole main area.
  pub(crate) fn open_automation_conversation(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(chat) = self.chats.iter().find(|chat| chat.read(cx).conversation.id == id).cloned() else { return };
    self.show_chat(&chat, window, cx);
  }

  /// The rail button of the Automations page.
  pub(super) fn render_automations_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let chosen = self.composer.is_none() && self.shown_chat.is_none() && self.automations_open;
    // This button, and not the Activity one, counts the runs that wait for the user.
    let waiting = self
      .chats
      .iter()
      .map(|chat| chat.read(cx))
      .filter(|chat| !chat.conversation.archived && chat.shown_status() != ws_conversation::Status::Working)
      .filter(|chat| chat.conversation.awaits_user() && self.is_automation_run(&chat.conversation, cx))
      .count();
    let button = activity_tab(
      "automations-toggle",
      Icon::empty().path("icons/calendar-clock.svg"),
      tr("commonAutomations"),
      chosen,
      &palette,
      move |_, window, cx| workspace.update(cx, |this, cx| this.show_automations(window, cx)),
    );
    div().relative().size_9().flex_none().child(button).children((waiting > 0).then(|| activity_corner_count(waiting, cx)))
  }

  /// Gives the main area to the Automations page.
  fn show_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    self.automations_open = true;
    if self.automations_page.is_none() {
      let (settings, workspace) = (self.settings.clone(), cx.weak_entity());
      self.automations_page = Some(cx.new(|cx| AutomationsPage::new(settings, workspace, window, cx)));
    }
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// Starts a run the user asked for and shows its conversation: in the panel while the Automations page is on screen.
  pub(crate) fn run_automation_now(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let Ok(chat) = self.run_automation(automation, true, window, cx) else { return };
    if self.automations_open && self.shown_chat.is_none() && self.composer.is_none() {
      let id = chat.read(cx).conversation.id.clone();
      self.peek_automation_run(&id, window, cx);
    } else {
      self.show_chat(&chat, window, cx);
    }
  }

  /// Starts one run: the automation's prompt, sent to a conversation in the folder of its project. Returns that conversation,
  /// or why the run could not start, which is also told in a notification.
  ///
  /// With `ask`, the user is at the screen: what was not agreed to yet is asked for, and the run starts once they agree. The
  /// error is then empty, as nothing has failed.
  pub(crate) fn run_automation(
    &mut self,
    automation: Automation,
    ask: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Entity<Chat>, String> {
    let agents = self.settings.read(cx).preferences.agents.clone();
    let name = automation.name.clone();
    let id = automation.id.clone();
    let running = self.settings.read(cx).preferences.agents.automations.iter().any(|saved| saved.id == id && saved.running(now()));
    if running {
      let said = trf("automationsNameStill", &[&name]);
      window.push_notification(crate::failure(said.clone()), cx);
      return Err(said);
    }
    // Said on screen and kept in the history, since nobody may be looking.
    let failed = move |this: &mut Self, reason: &str, window: &mut Window, cx: &mut Context<Self>| {
      this.note_run(&id, cx, |automation| automation.refused_run(now(), reason));
      let said = trf("automationsNameNotRun", &[&name, &reason]);
      window.push_notification(crate::failure(said.clone()), cx);
      said
    };
    let Some(assistant) = enabled(&agents).into_iter().find(|assistant| assistant.id == automation.agent && !assistant.chat.is_empty()) else {
      return Err(failed(self, tr("automationsAgentSwitched"), window, cx));
    };
    // A removed account is reported rather than replaced, which would spend the limits of one that was not chosen for this.
    let Ok(account) = agents.automation_account(&automation).map(|account| account.map(|account| account.id.clone())) else {
      return Err(failed(self, tr("automationsAccountMissing"), window, cx));
    };
    // One that keeps a conversation goes on in it, unless that was archived, deleted or belongs to another project or agent by
    // now, or another account was chosen for the automation since.
    let earlier = self.chats.iter().find(|chat| {
      let conversation = &chat.read(cx).conversation;
      automation.same_conversation
        && conversation.id == automation.conversation
        && conversation.project == automation.project
        && conversation.assistant == automation.agent
        && (automation.account.is_empty() || conversation.account == account)
        && !conversation.archived
    });
    let earlier = earlier.cloned();
    let provider = agents.provider(&assistant.id);
    let name_of = |choices: &[crate::assistants::Choice], name: &str| named(choices, name).map(|at| choices[at].name.clone());
    let wanted = |own: &str, usual: &str| if own.is_empty() { usual.to_string() } else { own.to_string() };
    let mut conversation = Conversation::new(automation.project.clone(), automation.project.clone(), &assistant.id);
    conversation.title = automation.name.clone();
    conversation.automation = automation.id.clone();
    conversation.model = name_of(&assistant.models, &wanted(&automation.model, &provider.model));
    conversation.effort = name_of(&assistant.efforts, &wanted(&automation.effort, &provider.effort));
    conversation.mode = default_mode(&assistant, &agents).map(|at| assistant.modes[at].name.clone());
    let mode = match &earlier {
      Some(chat) => chat.read(cx).conversation.mode.clone(),
      None => conversation.mode.clone(),
    };
    // A folder that is gone cannot be worked in, and asking to trust it would make no sense.
    if !automation.project.is_dir() {
      return Err(failed(self, tr("automationsProjectMissing"), window, cx));
    }
    let unrestricted = unrestricted(&assistant.modes, mode.as_deref());
    match crate::trust_gate::needed(&self.settings.read(cx).trust, &automation.project, &automation.project, unrestricted) {
      // Someone who pressed the button can answer, so nothing is noted as failed and the run starts over once they agree.
      Some(permission) if ask => {
        self.ask_permission(permission, move |this, window, cx| this.run_automation_now(automation.clone(), window, cx), window, cx);
        return Err(String::new());
      }
      // Otherwise nobody may be looking, so what was not agreed to is reported instead of asked for.
      Some(Permission::Trust(_)) => {
        return Err(failed(self, tr("automationsTrustProject"), window, cx));
      }
      Some(Permission::FullAccess(_)) => {
        return Err(failed(self, tr("automationsStartConversation"), window, cx));
      }
      None => {}
    }
    // Issues other conversations are on are still open, so the run is told to leave them.
    let going_on = earlier.as_ref().map(|chat| chat.read(cx).conversation.id.clone());
    let taken = self.taken_issues(&automation.project, going_on.as_deref(), cx);
    let prompt = crate::automation_claims::prompt_with_claims(&automation.prompt, &taken);
    let chat = match earlier {
      Some(chat) => {
        let conversation = &chat.read(cx).conversation;
        // A second message would cut into the turn, or answer a question nobody read.
        if conversation.working || !conversation.waiting.is_empty() {
          return Err(failed(self, tr("automationsConversationStill"), window, cx));
        }
        chat.update(cx, |chat, cx| chat.send(prompt, cx));
        cx.notify();
        chat
      }
      None => {
        conversation.account = account;
        self.start_quietly(conversation, prompt, window, cx)
      }
    };
    self.keep_automation_conversation(&automation.id, &chat, cx);
    let conversation = chat.read(cx).conversation.id.clone();
    self.note_run(&automation.id, cx, |saved| saved.begin_run(now(), conversation));
    Ok(chat)
  }

  /// The issues of `project` that conversations other than `own` are on. A run holds what it claimed until its conversation is
  /// archived or deleted, or the run failed, so that a retry can take them up again. A thread started from an issue holds it
  /// while it works or its issue is in progress or in review.
  pub(super) fn taken_issues(&self, project: &Path, own: Option<&str>, cx: &App) -> std::collections::BTreeSet<u64> {
    let automations = &self.settings.read(cx).preferences.agents.automations;
    let failed = |id: &str| {
      let last = automations.iter().flat_map(|automation| &automation.runs).rfind(|run| run.conversation == id);
      last.is_some_and(|run| matches!(run.outcome, ws_storage::RunOutcome::Failed(_)))
    };
    let mut taken = std::collections::BTreeSet::new();
    for chat in &self.chats {
      let conversation = &chat.read(cx).conversation;
      // Discarded work is gone from the folder, so its issues are free again.
      if conversation.archived || conversation.discarded || conversation.project != project || own == Some(conversation.id.as_str()) {
        continue;
      }
      if !conversation.automation.is_empty() {
        if !failed(&conversation.id) {
          taken.extend(crate::automation_claims::held_issues(&conversation.items.peek()));
        }
      } else if conversation.working
        || !conversation.waiting.is_empty()
        || matches!(conversation.issue_stage, Some(ws_conversation::IssueStage::InProgress | ws_conversation::IssueStage::InReview))
      {
        taken.extend(crate::automation_claims::started_from_issues(conversation.items.opening()));
      }
    }
    taken
  }

  /// Notes the conversation of a saved automation's last run, for one that goes on in it.
  fn keep_automation_conversation(&mut self, id: &str, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    let conversation = chat.read(cx).conversation.id.clone();
    self.settings.update(cx, |model, cx| {
      let saved = model.preferences.agents.automations.iter_mut().find(|automation| automation.id == id);
      if let Some(automation) = saved.filter(|automation| automation.conversation != conversation) {
        automation.conversation = conversation;
        cx.notify();
      }
    });
  }

  /// Adds a conversation and sends its first message, leaving what is on screen as it is.
  pub(super) fn start_quietly(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) -> Entity<Chat> {
    let chat = self.add_chat(conversation, window, cx);
    chat.update(cx, |chat, cx| chat.send(message, cx));
    cx.notify();
    chat
  }

  /// The last usage an open conversation on this account reported, and when; nothing and 0 when none did.
  pub(crate) fn account_limits(&self, agent: &str, account: Option<&str>, cx: &App) -> (Limits, u64) {
    self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.assistant == agent && conversation.account.as_deref() == account)
      .filter(|conversation| conversation.limits != Limits::default())
      .max_by_key(|conversation| conversation.limits_at)
      .map(|conversation| (conversation.limits, conversation.limits_at))
      .unwrap_or_default()
  }

  /// Opens a tab of the computer's own terminal and types `line` into it, for things that ask questions such as a sign-in.
  pub(crate) fn run_in_computer_terminal(&mut self, line: String, window: &mut Window, cx: &mut Context<Self>) {
    let existing = std::env::home_dir().is_some_and(|home| self.terminal_tabs.get(&home).is_some_and(|tabs| !tabs.is_empty()));
    self.leave_settings();
    self.system_terminal = false;
    self.show_full_terminal(&crate::ShowFullTerminal, window, cx);
    if existing {
      self.new_terminal(&crate::NewTerminal, window, cx);
    }
    let Some(root) = self.terminal_root() else { return };
    let Some(terminal) = self.terminal_tabs.get(&root).and_then(|tabs| tabs.tabs.get(tabs.active)).and_then(|node| node.panes().last().cloned())
    else {
      return;
    };
    terminal.update(cx, |terminal, cx| terminal.run_line(&line, cx));
  }
}
