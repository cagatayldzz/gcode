//! Running the automations: a look every minute for the ones that are due, and each run as a conversation that starts without
//! taking over the window.

use super::*;
use crate::assistants::{default_mode, enabled, named};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ws_conversation::{Conversation, Limits};
use ws_storage::Automation;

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
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let due: Vec<Automation> =
      self.settings.read(cx).preferences.agents.automations.iter().filter(|automation| automation.due(now)).cloned().collect();
    if due.is_empty() {
      return;
    }
    self.settings.update(cx, |model, cx| {
      model.preferences.agents.automations.iter_mut().filter(|automation| automation.due(now)).for_each(|automation| automation.last_run = now);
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

  /// Starts one run: a new conversation with the automation's prompt, in a worktree of its own when new sessions get one.
  pub(crate) fn run_automation(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let agents = self.settings.read(cx).preferences.agents.clone();
    let name = automation.name.clone();
    let failed = move |reason: &str| crate::failure(format!("{name} did not run: {reason}"));
    let Some(assistant) = enabled(&agents).into_iter().find(|assistant| assistant.id == automation.agent && !assistant.chat.is_empty()) else {
      window.push_notification(failed("its agent is switched off."), cx);
      return;
    };
    // Nobody may be looking, so a missing trust is reported instead of asked for.
    if !self.project_trusted(&automation.project, cx) {
      window.push_notification(failed("trust its project first."), cx);
      return;
    }
    let provider = agents.provider(&assistant.id);
    let name_of = |choices: &[crate::assistants::Choice], name: &str| named(choices, name).map(|at| choices[at].name.clone());
    let mut conversation = Conversation::new(automation.project.clone(), automation.project.clone(), &assistant.id);
    conversation.model = name_of(&assistant.models, &provider.model);
    conversation.effort = name_of(&assistant.efforts, &provider.effort);
    conversation.mode = default_mode(&assistant, &agents).map(|at| assistant.modes[at].name.clone());
    conversation.account = agents.selected_account(&assistant.id).map(|account| account.id.clone());
    let project = automation.project.clone();
    if !agents.worktree || ws_git::head_commit_id(&project).is_err() {
      self.start_quietly(conversation, automation.prompt, window, cx);
      return;
    }
    let setup = self.projects.projects.iter().find(|entry| entry.path == project).map(|entry| entry.worktree_setup.clone()).unwrap_or_default();
    let folder = project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = ws_storage::data_dir().join("worktrees").join(folder);
    let wanted = crate::branch_name::branch_name(&automation.name);
    let work = cx.background_executor().spawn(async move {
      std::fs::create_dir_all(&parent).map_err(|error| error.to_string())?;
      let branch = super::composer::free_name(&project, &parent, &wanted)?;
      let head = ws_git::head_commit_id(&project)?;
      let path = ws_git::add_worktree_at_commit(&project, &parent.join(&branch), &branch, &head)?;
      let problem = super::worktrees::run_worktree_command(&setup, &path).err();
      Ok::<_, String>((path, problem))
    });
    cx.spawn_in(window, async move |this, cx| {
      let made = work.await;
      let _ = this.update_in(cx, |this, window, cx| match made {
        Ok((path, problem)) => {
          if let Some(problem) = problem {
            window.push_notification(crate::failure(format!("The worktree's setup command failed: {problem}")), cx);
          }
          conversation.folder = path;
          this.refresh_worktree_parents();
          this.start_quietly(conversation, automation.prompt, window, cx);
        }
        Err(error) => window.push_notification(failed(&error), cx),
      });
    })
    .detach();
  }

  /// Adds a conversation and sends its first message, leaving what is on screen as it is.
  fn start_quietly(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let chat = self.add_chat(conversation, window, cx);
    chat.update(cx, |chat, cx| chat.send(message, cx));
    cx.notify();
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
