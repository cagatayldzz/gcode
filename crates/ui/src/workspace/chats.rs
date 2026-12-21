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
      ChatEvent::TerminalToggled => {
        // Opening the drawer starts a shell in the project when there is none, and puts the keyboard in it.
        if chat.read(cx).terminal_open {
          this.ensure_terminal(window, cx);
          this.focus_terminal(window, cx);
        }
        cx.notify();
      }
      ChatEvent::Review => {
        let folder = chat.read(cx).conversation.folder.clone();
        this.enter_chat_folder(folder, window, cx);
        this.select_sidebar_tab(SidebarTab::Git, window, cx);
      }
      ChatEvent::Open(path) => {
        let (folder, path) = (chat.read(cx).conversation.folder.clone(), path.clone());
        if !path.is_file() {
          window.push_notification(crate::failure(format!("{} is not there any more.", path.display())), cx);
          return;
        }
        this.enter_chat_folder(folder, window, cx);
        this.open_file(path, window, cx);
      }
    });
    self._chat_subscriptions.push(subscription);
    self.chats.push(chat.clone());
    chat
  }

  /// Leaves the conversation for the files of the folder it works in, which may be a worktree of its project.
  fn enter_chat_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&folder) && folder != super::navigator::threads_dir() && folder.is_dir() {
      self.focus_handle.focus(window, cx);
      self.switch_project(window, cx, move |projects| projects.add(folder));
      self.refresh_worktree_parents();
    }
    self.show_code(window, cx);
  }

  /// Starts a conversation with its first message and shows it.
  pub(super) fn begin_chat(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let chat = self.add_chat(conversation, window, cx);
    self.show_chat(&chat, window, cx);
    chat.update(cx, |chat, cx| chat.send(message, cx));
  }

  /// Shows a conversation, with its project as the open one.
  pub(super) fn show_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    // The drawer's buttons belong to the drawer only.
    self.clear_drawer_actions(cx);
    let project = chat.read(cx).conversation.project.clone();
    // A thread belongs to no project: the open one stays.
    if self.projects.active.as_ref() != Some(&project) && project != super::navigator::threads_dir() && project.is_dir() {
      self.focus_handle.focus(window, cx);
      self.switch_project(window, cx, move |projects| projects.add(project));
    }
    self.leave_settings();
    self.shown_chat = Some(chat.clone());
    chat.update(cx, |chat, cx| {
      chat.conversation.unseen = false;
      cx.notify();
    });
    let chat = chat.clone();
    window.defer(cx, move |window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)));
    cx.notify();
  }

  /// Starts the process of a conversation. It runs the project's own instructions and hooks, so the project must be trusted.
  fn connect_chat(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let project = chat.read(cx).conversation.project.clone();
    if !self.project_trusted(&project, cx) {
      chat.update(cx, |chat, cx| chat.failed("Trust this project to start an assistant in it, then send the message again.".into(), cx));
      self.ask_to_trust(project, "run an assistant in it", |_, _, _| {}, window, cx);
      return;
    }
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
        .description("Its messages are removed from this app. Files the assistant changed, and the worktree and branch it worked on, stay.")
        .width(px(430.))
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
