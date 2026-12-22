//! The conversations of the window: opening them, starting their processes and removing them.

use super::*;
use crate::chat::{Chat, ChatEvent};
use ws_conversation::{load_all, remove, Conversation, Start};

/// Where conversations are saved.
pub(super) fn conversations_dir() -> PathBuf {
  ws_storage::data_dir().join("conversations")
}

impl Workspace {
  /// Reads the saved conversations in the background and lists them.
  pub(super) fn load_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn(async { load_all(&conversations_dir()) });
    cx.spawn_in(window, async move |this, cx| {
      let saved = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        for conversation in saved {
          this.add_chat(conversation, window, cx);
        }
        this.keep_branch_names(cx);
        cx.notify();
      });
    })
    .detach();
  }

  /// Makes the screen of a conversation and listens to it.
  pub(super) fn add_chat(&mut self, conversation: Conversation, window: &mut Window, cx: &mut Context<Self>) -> Entity<Chat> {
    let settings = self.settings.clone();
    let chat = cx.new(|cx| Chat::new(conversation, conversations_dir(), settings, window, cx));
    let subscription = cx.subscribe_in(&chat, window, |this, chat, event: &ChatEvent, window, cx| match event {
      ChatEvent::Connect => this.connect_chat(chat.clone(), window, cx),
      ChatEvent::Changed => cx.notify(),
      ChatEvent::Touched(files) => this.touched_by_chat(chat.clone(), files.clone(), cx),
      ChatEvent::Status(status) => this.judge_chat(chat.clone(), *status, window, cx),
      ChatEvent::Favorite(key) => this.toggle_favorite_model(key.clone(), cx),
      ChatEvent::Card(request) => {
        let project = chat.read(cx).conversation.project.clone();
        this.card_request(project, *request, window, cx);
      }
      ChatEvent::TerminalToggled => {
        // An open drawer shows what it has, or offers what it can open; nothing is started by opening it.
        if chat.read(cx).terminal_open {
          // Its shells are those of the conversation's own project, so that one is opened under it.
          let project = chat.read(cx).conversation.project.clone();
          this.open_chat_project(project, window, cx);
          this.focus_terminal(window, cx);
        }
        cx.notify();
      }
      ChatEvent::DetailsOpened => this.watch_card_changes(chat, cx),
      ChatEvent::Review => {
        let project = chat.read(cx).conversation.project.clone();
        this.enter_chat_project(project, window, cx);
        this.select_sidebar_tab(SidebarTab::Git, window, cx);
      }
      ChatEvent::Open(path) => {
        let (project, path) = (chat.read(cx).conversation.project.clone(), path.clone());
        if !path.is_file() {
          window.push_notification(crate::failure(format!("{} is not there any more.", path.display())), cx);
          return;
        }
        this.enter_chat_project(project, window, cx);
        this.open_file(path, window, cx);
      }
    });
    self._chat_subscriptions.push(subscription);
    self.chats.push(chat.clone());
    chat
  }

  /// Gives a conversation the files that changed during its turn. Several conversations work in one folder, so a file that a tool of
  /// another one wrote is left to that one, unless this one wrote it too.
  fn touched_by_chat(&mut self, chat: Entity<Chat>, mut files: Vec<PathBuf>, cx: &mut Context<Self>) {
    let own = chat.read(cx).conversation.written_files();
    let others: HashSet<PathBuf> =
      self.chats.iter().filter(|other| **other != chat).flat_map(|other| other.read(cx).conversation.written_files()).collect();
    files.retain(|file| own.contains(file) || !others.contains(file));
    if !files.is_empty() {
      chat.update(cx, |chat, cx| chat.touch(files, cx));
    }
  }

  /// Makes a conversation's project the open one without leaving what is on screen. A thread of no project changes nothing.
  pub(super) fn open_chat_project(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&project) && project != super::navigator::threads_dir() && project.is_dir() {
      self.select_project_keeping_view(project, window, cx);
    }
  }

  /// Leaves the conversation for the files of its project.
  fn enter_chat_project(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&project) && project != super::navigator::threads_dir() && project.is_dir() {
      self.focus_handle.focus(window, cx);
      self.switch_project(window, cx, move |projects| projects.add(project));
    }
    self.show_code(window, cx);
  }

  /// Starts a conversation with its first message and shows it.
  pub(super) fn begin_chat(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let chat = self.add_chat(conversation, window, cx);
    self.keep_branch_names(cx);
    self.show_chat(&chat, window, cx);
    // Starting one is a choice of its project, unlike reading one.
    let project = chat.read(cx).conversation.project.clone();
    self.open_chat_project(project, window, cx);
    chat.update(cx, |chat, cx| chat.send(message.clone(), cx));
    self.name_chat(&chat, message, cx);
  }

  /// What the process of a conversation is started with.
  pub(super) fn show_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    // The drawer's buttons belong to the drawer only.
    self.clear_drawer_actions(cx);
    self.leave_settings();
    // Reading a conversation leaves the open project alone. A terminal drawer left open in one of another project is closed, since
    // the shells on hand belong to the open project; opening it again goes there.
    if self.projects.active.as_ref() != Some(&chat.read(cx).conversation.project) {
      chat.update(cx, |chat, _| chat.terminal_open = false);
    }
    self.shown_chat = Some(chat.clone());
    self.sync_card(cx);
    // Its own lines are counted at once when its card is open.
    self.watch_card_changes(chat, cx);
    chat.update(cx, |chat, cx| {
      chat.conversation.unseen = false;
      // A conversation opens on its newest message.
      chat.stick_to_end();
      cx.notify();
    });
    let chat = chat.clone();
    window.defer(cx, move |window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)));
    cx.notify();
  }

  /// Starts the process of a conversation. Trust is asked once, when a project is added, never when a conversation starts.
  fn connect_chat(&mut self, chat: Entity<Chat>, _: &mut Window, cx: &mut Context<Self>) {
    chat.update(cx, |chat, _| chat.leave_missing_folder());
    let start = self.chat_start(&chat, cx);
    chat.update(cx, |chat, cx| chat.connect(start, cx));
  }

  /// The program, folder and environment of a conversation's process.
  fn chat_start(&self, chat: &Entity<Chat>, cx: &App) -> Result<Start, String> {
    let chat = chat.read(cx);
    let conversation = &chat.conversation;
    let assistant = chat.assistant(cx).ok_or("This assistant is not offered any more.")?;
    if !conversation.folder.is_dir() {
      return Err("The folder of this conversation is gone.".into());
    }
    let mut arguments = assistant.chat.clone();
    // Switching the branch would change it under the user and every other conversation of the folder.
    arguments.extend(crate::assistants::folder_instructions(&assistant));
    let chosen = [(&assistant.models, &conversation.model), (&assistant.modes, &conversation.mode), (&assistant.efforts, &conversation.effort)];
    for (choices, name) in chosen {
      let choice = name.as_ref().and_then(|name| choices.iter().find(|choice| &choice.name == name));
      arguments.extend(choice.into_iter().flat_map(|choice| choice.args.clone()));
    }
    if let (Some(flag), Some(session)) = (&assistant.resume_flag, &conversation.session) {
      arguments.extend([flag.clone(), session.clone()]);
    }
    let program = Start::login_shell(&assistant.program, &arguments);
    let launch = Launch { project: conversation.project.clone(), kind: ProcessKind::Agent };
    let (program, mut environment) = self.launch_parts(Some(program), &launch, cx);
    // A session is kept with the account that started it, so the conversation stays on that one.
    if let (Some(account), Some(commands)) = (&conversation.account, &assistant.account) {
      let agents = &self.settings.read(cx).preferences.agents;
      let account = agents.account(account).ok_or("The account of this conversation was removed.")?;
      environment.push((commands.variable.clone(), account.folder().to_string_lossy().into_owned()));
    }
    let program = program.ok_or("There is nothing to run.")?;
    Ok(Start { program, folder: conversation.folder.clone(), environment })
  }

  /// Asks before deleting a conversation.
  pub(super) fn confirm_remove_chat(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat) = (workspace.clone(), chat.clone());
      alert
        .centered_modal()
        .title("Delete this conversation?")
        .description("Its messages are removed from this app. Files the assistant changed stay.")
        .confirm()
        .ok_text("Delete")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.remove_chat(&chat, window, cx));
          true
        })
    });
  }

  /// Ends a conversation's process and deletes its file.
  fn remove_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let id = chat.read(cx).conversation.id.clone();
    if let Err(error) = remove(&conversations_dir(), &id) {
      window.push_notification(crate::failure(format!("Could not delete the conversation: {error}")), cx);
      return;
    }
    if self.shown_chat.as_ref() == Some(chat) {
      self.shown_chat = None;
      self.focus_handle.focus(window, cx);
    }
    self.chats.retain(|other| other != chat);
    cx.notify();
  }
}
