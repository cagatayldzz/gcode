//! Running the automations: a look every minute for the ones that are due, and each run as a conversation that starts without
//! taking over the window.

use super::*;
use crate::{
  assistants::{default_mode, enabled, named, unrestricted},
  automations_page::AutomationsPage,
  chat::Chat,
  trust_gate::Permission,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ws_conversation::{Conversation, Limits};
use ws_storage::Automation;

/// The id of the extension in `extensions/automations` that switches this feature on.
const EXTENSION: &str = "automations";

/// How often the schedule is looked at.
const TICK: Duration = Duration::from_secs(60);

impl Workspace {
  /// Looks at the schedule every minute for as long as the window is open.
  pub(super) fn watch_automations(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| loop {
      cx.background_executor().timer(TICK).await;
      if this.update_in(cx, |this, window, cx| this.run_due_automations(window, cx)).is_err() {
        return;
      }
    })
  }

  /// Starts every automation whose time has come. The time is noted first, so that another window of the profile leaves it alone.
  fn run_due_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // A switched-off extension starts nothing; saved automations are kept and a missed time runs once it is on again.
    if !Self::automations_enabled(cx) {
      return;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let due: Vec<Automation> =
      self.settings.read(cx).preferences.agents.automations.iter().filter(|automation| automation.due(now)).cloned().collect();
    if due.is_empty() {
      return;
    }
    self.settings.update(cx, |model, cx| {
      model.preferences.agents.automations.iter_mut().filter(|automation| automation.due(now)).for_each(|automation| automation.advance(now));
      cx.notify();
    });
    for automation in due {
      self.run_automation(automation, window, cx);
    }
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

  /// The rail button of the Automations page.
  pub(super) fn render_automations_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let chosen = self.automations_open && self.composer.is_none() && self.shown_chat.is_none();
    let button =
      activity_tab("automations-toggle", Icon::empty().path("icons/calendar-clock.svg"), "Automations", chosen, &palette, move |_, window, cx| {
        workspace.update(cx, |this, cx| this.show_automations(window, cx))
      });
    div().relative().size_9().flex_none().child(button)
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

  /// Starts a run the user asked for and shows its conversation beside the Activity list.
  pub(crate) fn run_automation_now(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let Some(chat) = self.run_automation(automation, window, cx) else { return };
    self.leave_settings();
    self.activity_open = true;
    self.load_project_status(cx);
    let target = super::activity::Target::Chat(chat);
    self.open_activity_drawer(Self::session_id(&target), &target, window, cx);
  }

  /// Starts one run: the automation's prompt, sent to a conversation in the folder of its project. Returns that conversation,
  /// or nothing when the run could not start, which is told in a notification.
  fn run_automation(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Chat>> {
    let agents = self.settings.read(cx).preferences.agents.clone();
    let name = automation.name.clone();
    let failed = move |reason: &str| crate::failure(format!("{name} did not run: {reason}"));
    let Some(assistant) = enabled(&agents).into_iter().find(|assistant| assistant.id == automation.agent && !assistant.chat.is_empty()) else {
      window.push_notification(failed("its agent is switched off."), cx);
      return None;
    };
    // One that keeps a conversation goes on in it, unless that was archived, deleted or belongs to another project or agent by now.
    let earlier = self.chats.iter().find(|chat| {
      let conversation = &chat.read(cx).conversation;
      automation.same_conversation
        && conversation.id == automation.conversation
        && conversation.project == automation.project
        && conversation.assistant == automation.agent
        && !conversation.archived
    });
    let earlier = earlier.cloned();
    let provider = agents.provider(&assistant.id);
    let name_of = |choices: &[crate::assistants::Choice], name: &str| named(choices, name).map(|at| choices[at].name.clone());
    let wanted = |own: &str, usual: &str| if own.is_empty() { usual.to_string() } else { own.to_string() };
    let mut conversation = Conversation::new(automation.project.clone(), automation.project.clone(), &assistant.id);
    conversation.title = automation.name.clone();
    conversation.model = name_of(&assistant.models, &wanted(&automation.model, &provider.model));
    conversation.effort = name_of(&assistant.efforts, &wanted(&automation.effort, &provider.effort));
    conversation.mode = default_mode(&assistant, &agents).map(|at| assistant.modes[at].name.clone());
    let mode = match &earlier {
      Some(chat) => chat.read(cx).conversation.mode.clone(),
      None => conversation.mode.clone(),
    };
    // Nobody may be looking, so what was not agreed to is reported instead of asked for.
    let unrestricted = unrestricted(&assistant.modes, mode.as_deref());
    match crate::trust_gate::needed(&self.settings.read(cx).trust, &automation.project, &automation.project, unrestricted) {
      Some(Permission::Trust(_)) => {
        window.push_notification(failed("trust its project first."), cx);
        return None;
      }
      Some(Permission::FullAccess(_)) => {
        window.push_notification(failed("start a conversation with full access in its project once to confirm it."), cx);
        return None;
      }
      None => {}
    }
    let chat = match earlier {
      Some(chat) => {
        let conversation = &chat.read(cx).conversation;
        // A second message would cut into the turn, or answer a question nobody read.
        if conversation.working || !conversation.waiting.is_empty() {
          window.push_notification(failed("its conversation is still busy."), cx);
          return None;
        }
        chat.update(cx, |chat, cx| chat.send(automation.prompt, cx));
        cx.notify();
        chat
      }
      None => {
        conversation.account = agents.selected_account(&assistant.id).map(|account| account.id.clone());
        self.start_quietly(conversation, automation.prompt, window, cx)
      }
    };
    self.keep_automation_conversation(&automation.id, &chat, cx);
    Some(chat)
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
  fn start_quietly(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) -> Entity<Chat> {
    let chat = self.add_chat(conversation, window, cx);
    self.keep_branch_names(cx);
    chat.update(cx, |chat, cx| chat.send(message, cx));
    cx.notify();
    chat
  }

  /// The last usage an open conversation on this account reported.
  pub(crate) fn account_limits(&self, agent: &str, account: Option<&str>, cx: &App) -> Limits {
    self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.assistant == agent && conversation.account.as_deref() == account)
      .filter(|conversation| conversation.limits != Limits::default())
      .max_by_key(|conversation| conversation.updated)
      .map(|conversation| conversation.limits)
      .unwrap_or_default()
  }

  /// Opens a tab of the computer's own terminal and types `line` into it, for things that ask questions such as a sign-in.
  pub(crate) fn run_in_computer_terminal(&mut self, line: String, window: &mut Window, cx: &mut Context<Self>) {
    let existing = std::env::home_dir().is_some_and(|home| self.terminal_tabs.get(&home).is_some_and(|tabs| !tabs.is_empty()));
    self.leave_settings();
    self.system_terminal = false;
    self.toggle_full_terminal(&crate::ToggleFullTerminal, window, cx);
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
