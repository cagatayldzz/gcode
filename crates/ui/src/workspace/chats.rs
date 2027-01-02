//! The conversations of the window: opening them, starting their processes and removing them.

use super::*;
use crate::strings::{tr, trf};
use crate::{
  chat::{Chat, ChatEvent, GitAction},
  trust_gate::Permission,
};
use ws_conversation::{load_listing, remove, Conversation, Observer, Start, Unreadable};
use ws_conversation::{Refusal, Scope};

/// Where conversations are saved.
pub(super) fn conversations_dir() -> PathBuf {
  ws_storage::data_dir().join("conversations")
}

/// How many unreadable files are named one by one.
const NAMED: usize = 3;

/// What to say about the transcripts that cannot be read; `None` when there are none.
fn unreadable_message(unreadable: &[Unreadable]) -> Option<String> {
  let count = unreadable.len();
  let heading = match count {
    0 => return None,
    1 => tr("chatsSavedConversationFailed").to_string(),
    _ => trf("chatsCountSavedFailed", &[&count]),
  };
  let named = unreadable.iter().take(NAMED).map(|file| format!("{}: {}", file.path.display(), file.reason)).collect::<Vec<_>>().join("\n");
  let more = if count > NAMED { trf("chatsAndMore", &[&(count - NAMED)]) } else { String::new() };
  Some(trf("chatsHeadingNothing", &[&heading, &named, &more]))
}

impl Workspace {
  /// Reads the saved conversations in the background and lists them.
  pub(super) fn load_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Quitting ends the assistants; an update has handed the running ones over before. A quit that the development script asks for
    // hands them over here, to the build it starts next.
    let on_quit = cx.on_app_quit(|this, cx| {
      if cx.try_global::<crate::background_chats::BackgroundChats>().is_some_and(|background| background.restarting()) {
        this.hand_over_chats(cx);
      } else {
        for chat in &this.chats {
          chat.update(cx, |chat, _| chat.end_process());
        }
      }
      // What ending or handing over saved would be lost with the process if it only waited.
      for chat in &this.chats {
        chat.update(cx, |chat, _| chat.flush_save());
      }
      async {}
    });
    self._chat_subscriptions.push(on_quit);
    // Following starts before the read, so that nothing saved in between is missed.
    let observer = self.follow_chats(window, cx);
    let work = cx.background_executor().spawn(async move {
      let observer = observer.map(|folder| Observer::new(&folder));
      (load_listing(&conversations_dir()), observer)
    });
    cx.spawn_in(window, async move |this, cx| {
      let ((saved, unreadable), observer) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        // A conversation that cannot be read is told about, never just left out of the list.
        if let Some(message) = unreadable_message(&unreadable) {
          window.push_notification(crate::failure(message), cx);
        }
        for mut conversation in saved {
          // Saved ones that all read alike are told apart by their item.
          conversation.name_after_item();
          this.add_chat(conversation, window, cx);
        }
        this.watch_chats(observer, window, cx);
        // Stages the service never confirmed are sent again after a restart.
        this.send_pending_issue_moves(window, cx);
        this.check_bases(cx);
        // The saved conversations are listed: one of the reads the startup benchmark waits for.
        crate::startup::mark("chats");
        cx.notify();
      });
    })
    .detach();
  }

  /// Asks before a message leaves that brings much along; `send` runs when the user agrees, and the message stays in its box
  /// until then.
  pub(super) fn ask_large_addition(
    &mut self,
    tokens: usize,
    send: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let workspace = cx.entity();
    let send = std::rc::Rc::new(send);
    let description = SharedString::from(trf("chatsLargeAdditionDetail", &[&tokens]));
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, send) = (workspace.clone(), send.clone());
      alert.centered_modal().title(tr("chatsLargeAddition")).description(description.clone()).confirm().ok_text(tr("commonSend")).on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| send(this, window, cx));
          true
        },
      )
    });
  }

  /// Opens a new thread that goes on from `chat`: its box names that conversation, whose transcript then goes with the first
  /// message.
  fn branch_thread(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let (project, line) = (conversation.project.clone(), trf("chatsContinueThread", &[&conversation.id]));
    self.compose_in(project, line, window, cx);
  }

  /// Opens the box of a new conversation in the open project with `text` in it, for the user to read and send.
  pub(super) fn compose_with(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("commonOpenProjectFirst")), cx);
      return;
    };
    self.compose_in(project, text.to_string(), window, cx);
  }

  /// Opens the box of a new conversation in `project` and puts `line` above what is written there.
  pub(super) fn compose_in(&mut self, project: PathBuf, line: String, window: &mut Window, cx: &mut Context<Self>) {
    self.open_composer(project, window, cx);
    self.composer_input.update(cx, |input, cx| {
      // What was already being written stays, under the reference.
      let written = input.value();
      crate::message_box::write(input, crate::components::with_line(&line, &written), window, cx);
    });
    self.keep_draft(cx);
  }

  /// Opens the box of a new conversation in `project` with an issue or pull request added over it.
  pub(super) fn compose_about(&mut self, project: PathBuf, context: ws_conversation::TaskContext, window: &mut Window, cx: &mut Context<Self>) {
    // A message that is about another item stays as its own draft, so that each item keeps what was written about it.
    if self.composer.is_some() && self.composer_context.as_ref().is_some_and(|held| held.url != context.url) {
      self.set_draft_aside(window, cx);
    }
    self.open_composer(project, window, cx);
    // Set after opening, which empties a box that was closed.
    self.composer_context = Some(context);
    self.keep_draft(cx);
  }

  /// Makes the screen of a conversation and listens to it.
  pub(super) fn add_chat(&mut self, conversation: Conversation, window: &mut Window, cx: &mut Context<Self>) -> Entity<Chat> {
    let settings = self.settings.clone();
    let chat = cx.new(|cx| Chat::new(conversation, conversations_dir(), settings, window, cx));
    let workspace = cx.weak_entity();
    let actions = cx.new(|_| super::status_footer::HeaderActions(workspace.clone()));
    let usage = cx.new(|_| super::status_footer::UsageMeter(workspace.clone()));
    let resume = cx.new(|_| super::resume_card::ResumeCard { workspace, chat: chat.downgrade() });
    chat.update(cx, |chat, _| {
      chat.header_actions = Some(actions.into());
      chat.usage_meter = Some(usage.into());
      chat.resume_card = Some(resume.into());
    });
    // A conversation saved as cut off offers accounts at once, so their names and figures are asked for.
    if chat.read(cx).conversation.stopped_short() {
      cx.defer_in(window, |this, _, cx| this.read_account_figures(cx));
    }
    let subscription = cx.subscribe_in(&chat, window, |this, chat, event: &ChatEvent, window, cx| match event {
      ChatEvent::Connect => this.connect_chat(chat.clone(), window, cx),
      ChatEvent::NeedProjects => {
        // The same list, in the same order, as the box of a new conversation offers.
        let projects = this.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
        chat.update(cx, |chat, cx| chat.set_projects(projects, cx));
      }
      ChatEvent::Held(message, permission) => this.hold_message(chat.clone(), message, permission.clone(), window, cx),
      ChatEvent::OverLimit(message, refusal) => this.hold_over_limit(chat.clone(), message, *refusal, window, cx),
      ChatEvent::Elsewhere(message) => {
        if !message.is_empty() {
          chat.update(cx, |chat, cx| chat.restore_to_box(message, window, cx));
        }
        let held = crate::remote_continuation::held(&chat.read(cx).conversation.id, cx);
        window.push_notification(crate::failure(tr(if held { "continuationHeld" } else { "chatsConversationRunning" })), cx);
      }
      ChatEvent::LargeAddition(message, tokens, edit) => {
        let (chat, message, edit) = (chat.clone(), message.clone(), *edit);
        let send = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
          chat.update(cx, |chat, cx| chat.send_large(message.clone(), edit, window, cx));
        };
        this.ask_large_addition(*tokens, send, window, cx);
      }
      ChatEvent::Branch => this.branch_thread(chat, window, cx),
      ChatEvent::RenameBranch => this.ask_branch_name(chat.clone(), window, cx),
      ChatEvent::Changed => {
        // The name is taken as soon as the reply gives it, so that a run at work can already be told apart.
        this.name_automation_run(chat, cx);
        // An answer that arrives while its conversation is on screen is read already.
        this.see_shown_chat(window, cx);
        cx.notify();
      }
      ChatEvent::TurnBegan => {
        this.usage_at_turn(chat, false, cx);
        this.turn_began(chat, window, cx);
      }
      ChatEvent::ToolFinished(reach) => this.tool_finished(chat, reach.clone(), window, cx),
      ChatEvent::TurnEnded => {
        if chat.read(cx).conversation.stopped_short() {
          this.read_account_figures(cx);
        }
        // The turn has spent from its account's limits.
        this.usage_at_turn(chat, true, cx);
        this.name_automation_run(chat, cx);
        this.end_automation_run(chat, window, cx);
        this.turn_ended(chat, window, cx);
        this.log_turn_end(chat, cx);
        this.bound_histories(cx);
      }
      ChatEvent::Stalled(step) => this.tell_stalled(chat, step, window, cx),
      ChatEvent::LimitsReported => this.check_account_limit(window, cx),
      ChatEvent::LimitReached => this.tell_limit_reached(chat, window, cx),
      ChatEvent::Approve => this.approve(chat.clone(), window, cx),
      ChatEvent::CloseSolved => this.close_solved_issues(chat.clone(), window, cx),
      ChatEvent::OpenIssue(number) => this.open_solved_issue(chat, *number, window, cx),
      ChatEvent::Git(GitAction::Commit) => this.commit_conversation(chat.clone(), window, cx),
      ChatEvent::Git(GitAction::CommitPush) => this.commit_and_push(chat.clone(), window, cx),
      ChatEvent::Git(GitAction::PushTo) => this.ask_push_target(chat.clone(), window, cx),
      // The branch of this conversation; the folder stays on the branch it shows.
      ChatEvent::Git(GitAction::NewBranch) => this.ask_branch_name(chat.clone(), window, cx),
      // A pull acts on the project's folder, which has to be the open one.
      ChatEvent::Git(GitAction::Pull) => {
        let project = chat.read(cx).conversation.project.clone();
        this.open_chat_project(project, window, cx);
        this.pull_remote(window, cx);
      }
      ChatEvent::Restore(at) => this.confirm_restore(chat.clone(), *at, window, cx),
      ChatEvent::UpdateBase(base) => {
        let folder = chat.read(cx).conversation.folder.clone();
        this.catch_up(folder, base.clone(), false, window, cx);
      }
      ChatEvent::FixConflicts => this.fix_conflicts(chat.clone(), window, cx),
      ChatEvent::ReviewMove => {
        // Reviewing acts on the window's conversation, so one in the panel of a run is opened first.
        if this.panel_chat().as_ref() == Some(chat) {
          this.show_chat(chat, window, cx);
        }
        this.review_move(window, cx);
      }
      ChatEvent::Favorite(key) => this.toggle_favorite_model(key.clone(), cx),
      ChatEvent::UseAssistant(agent) => {
        // It goes on with the account that assistant was last used with.
        let account = this.settings.read(cx).preferences.agents.selected_account(agent).map(|account| account.id.clone());
        this.choose_for_app(agent.clone(), account, cx);
        chat.update(cx, |_, cx| cx.notify());
      }
      ChatEvent::ToggleSide => {
        this.set_side_open(!this.side_open(cx), cx);
      }
      ChatEvent::ToggleDrawer => {
        this.drawer_open = !this.drawer_open;
        // An open drawer shows what it has, or offers what it can open; nothing is started by opening it.
        if this.drawer_open {
          // Its shells are those of the conversation's own project, so that one is opened under it.
          let project = chat.read(cx).conversation.project.clone();
          this.open_chat_project(project, window, cx);
          this.focus_terminal(window, cx);
        }
        cx.notify();
      }
      // The diff opens in the panel beside the conversation, so that reviewing does not leave it.
      // While it is on screen the same button closes the panel; over another tab of an open panel it brings the diff forward.
      ChatEvent::Review if this.side_diff_shown(cx) => this.set_side_open(false, cx),
      ChatEvent::Review => {
        let project = chat.read(cx).conversation.project.clone();
        this.open_chat_project(project, window, cx);
        this.open_side_diff(window, cx);
      }
      ChatEvent::Aside(message) => this.bring_back(chat.clone(), message.clone(), window, cx),
      ChatEvent::ShowImage(path) => this.show_image(path.clone(), window, cx),
      ChatEvent::ShowVideo(path) => this.show_video(path.clone(), window, cx),
      ChatEvent::Image(command, path) => this.run_image_command(*command, path.clone(), window, cx),
      ChatEvent::Open(path) => {
        let (project, path) = (chat.read(cx).conversation.project.clone(), path.clone());
        if !path.is_file() {
          window.push_notification(crate::failure(trf("commonNotAnyMore", &[&path.display()])), cx);
          return;
        }
        // A picture is looked at where the user is; the editor is for the other files.
        if crate::attachment_marks::Kind::of(&path) == crate::attachment_marks::Kind::Image {
          this.show_image(path, window, cx);
          return;
        }
        this.enter_chat_project(project, window, cx);
        this.open_file(path, window, cx);
      }
    });
    // The issue a conversation was started from follows every change of its work.
    let stage = cx.observe_in(&chat, window, |this, chat, window, cx| this.report_issue_stage(chat, window, cx));
    self.chat_listeners.insert(chat.entity_id(), [subscription, stage]);
    self.chats.push(chat.clone());
    // A turn an update left running goes on here.
    chat.update(cx, |chat, cx| chat.resume(cx));
    chat
  }

  /// Makes a conversation's project the open one without leaving what is on screen. A thread of no project changes nothing.
  pub(super) fn open_chat_project(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&project) && project != super::navigator::threads_dir() && project.is_dir() {
      self.select_project_keeping_view(project, window, cx);
    }
  }

  /// Leaves the conversation for the files of its project.
  pub(super) fn enter_chat_project(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&project) && project != super::navigator::threads_dir() && project.is_dir() {
      self.focus_handle.focus(window, cx);
      self.switch_project(window, cx, move |projects| projects.add(project));
    }
    self.show_code(window, cx);
  }

  /// Starts a conversation with its first message and shows it.
  pub(super) fn begin_chat(&mut self, conversation: Conversation, message: String, window: &mut Window, cx: &mut Context<Self>) {
    let chat = self.add_chat(conversation, window, cx);
    self.show_chat(&chat, window, cx);
    // Starting one is a choice of its project, unlike reading one.
    let project = chat.read(cx).conversation.project.clone();
    self.open_chat_project(project, window, cx);
    chat.update(cx, |chat, cx| chat.send(message, cx));
    self.check_bases(cx);
    self.name_chat(&chat, cx);
  }

  /// What the process of a conversation is started with.
  pub(super) fn show_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    self.shown_chat = Some(chat.clone());
    // One that was in the panel of a run takes the whole area, with its own header again.
    self.run_panel.take_if(|panel| panel == chat);
    chat.update(cx, |chat, _| chat.embedded = false);
    // Its assistant is now among the last to be ended for the limit on idle ones.
    crate::warm_sessions::visited(&chat.downgrade(), cx);
    // Reading a conversation leaves the open project alone, unless the drawer is open: it stays open for every conversation, and
    // its shells must be those of the project of the one on screen.
    if self.drawer_open {
      let project = chat.read(cx).conversation.project.clone();
      self.open_chat_project(project, window, cx);
    }
    self.sync_card(cx);
    // Its panel's diff may be older than what happened since it was last on screen.
    self.reload_side_diff(cx);
    // Its own lines are counted at once, for the header.
    self.watch_card_changes(chat, cx);
    // The project's list of assistants that are off bounds where the next message may move the conversation.
    let off = self.projects.projects.iter().find(|entry| entry.path == chat.read(cx).conversation.project);
    let off = off.map(|entry| entry.disabled_assistants.clone()).unwrap_or_default();
    chat.update(cx, |chat, cx| {
      chat.assistants_off = off;
      // Opening a conversation reads it, which is saved so that it stays read after a restart.
      if std::mem::take(&mut chat.conversation.unseen) {
        chat.changed(cx);
      }
      // A conversation opens on its newest message.
      chat.stick_to_end();
      cx.notify();
    });
    let chat = chat.clone();
    window.defer(cx, move |window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)));
    // The one just left may now be more than is kept.
    self.bound_histories(cx);
    cx.notify();
  }

  /// Tells each conversation whether it is on screen, which decides whether its streaming text is drawn.
  pub(super) fn mark_shown_chat(&mut self, cx: &mut Context<Self>) {
    let panel = self.panel_chat();
    for chat in &self.chats {
      // The one in the panel of a run is on screen too, so its text is drawn as it streams.
      let shown = self.shown_chat.as_ref() == Some(chat) || panel.as_ref() == Some(chat);
      chat.update(cx, |chat, cx| chat.set_shown(shown, cx));
    }
  }

  /// Marks the conversation on screen as read. One that finished while the window was in the background stays unread until the
  /// user comes back to it.
  pub(super) fn see_shown_chat(&mut self, window: &Window, cx: &mut Context<Self>) {
    let Some(chat) = self.shown_chat.clone().or_else(|| self.panel_chat()) else { return };
    // Checked first, as saving reports a change, which leads back here.
    if !window.is_window_active() || !chat.read(cx).conversation.unseen {
      return;
    }
    chat.update(cx, |chat, cx| {
      chat.conversation.unseen = false;
      chat.changed(cx);
    });
  }

  /// Puts a message that may not be sent yet back into its box, and asks for what is missing. Agreeing sends it.
  fn hold_message(&mut self, chat: Entity<Chat>, message: &str, permission: Permission, window: &mut Window, cx: &mut Context<Self>) {
    chat.update(cx, |chat, cx| chat.restore_to_box(message, window, cx));
    self.ask_permission(permission, move |_, window, cx| chat.update(cx, |chat, cx| chat.submit(window, cx)), window, cx);
  }

  /// Puts a message that would pass a token limit back into its box and asks whether to send it all the same.
  fn hold_over_limit(&mut self, chat: Entity<Chat>, message: &str, refusal: Refusal, window: &mut Window, cx: &mut Context<Self>) {
    chat.update(cx, |chat, cx| chat.restore_to_box(message, window, cx));
    let named = |scope| match scope {
      Scope::Turn => tr("spendingScopeTurn"),
      Scope::Thread => tr("spendingScopeThread"),
      Scope::Workflow => tr("spendingScopeWorkflow"),
    };
    let description = SharedString::from(match refusal {
      Refusal::Over { scope, tokens, cap } => trf("spendingOver", &[&named(scope), &tokens, &cap]),
      Refusal::Unknown { scope } => trf("spendingUnknown", &[&named(scope)]),
    });
    window.open_alert_dialog(cx, move |alert, _, _| {
      let chat = chat.clone();
      alert.centered_modal().title(tr("spendingLimit")).description(description.clone()).confirm().ok_text(tr("spendingSendAnyway")).on_ok(
        move |_, window, cx| {
          chat.update(cx, |chat, cx| {
            chat.allow_over(cx);
            chat.submit(window, cx);
          });
          true
        },
      )
    });
  }

  /// Starts the process of a conversation, only with what the user agreed to.
  fn connect_chat(&mut self, chat: Entity<Chat>, _: &mut Window, cx: &mut Context<Self>) {
    chat.update(cx, |chat, _| chat.leave_missing_folder());
    // A terminal holds the session, so not even the list of commands is asked of a second process.
    if crate::remote_continuation::held(&chat.read(cx).conversation.id, cx) {
      return;
    }
    // Messages are held before they get here; this covers a start without one, such as for the list of commands.
    if chat.read(cx).permission_needed(cx).is_some() {
      chat.update(cx, |chat, cx| {
        if chat.has_queued() {
          chat.failed(tr("chatsSendMessageAgain").into(), cx);
        }
      });
      return;
    }
    let start = self.chat_start(&chat, cx);
    chat.update(cx, |chat, cx| chat.connect(start, cx));
  }

  /// The program, folder and environment of a conversation's process.
  fn chat_start(&self, chat: &Entity<Chat>, cx: &App) -> Result<(Start, Vec<String>), String> {
    let chat = chat.read(cx);
    let conversation = &chat.conversation;
    let assistant = chat.assistant(cx).ok_or(tr("chatsAssistantNot"))?;
    if !conversation.folder.is_dir() {
      return Err(tr("chatsFolderConversation").into());
    }
    let mut arguments = assistant.chat.clone();
    // Switching the branch would change it under the user and every other conversation of the folder.
    let instructions = crate::assistants::folder_instructions(&assistant);
    // The assistant reads them with every session, so their size is noted beside what is added to a message. Never their text.
    let size: usize = instructions.iter().map(|argument| argument.chars().count()).sum();
    ws_activity::record("chat", || format!("the assistant is given {size} characters of folder instructions and their options"));
    arguments.extend(instructions);
    let chosen = [(&assistant.models, &conversation.model), (&assistant.modes, &conversation.mode), (&assistant.efforts, &conversation.effort)];
    for (choices, name) in chosen {
      let choice = name.as_ref().and_then(|name| choices.iter().find(|choice| &choice.name == name));
      arguments.extend(choice.into_iter().flat_map(|choice| choice.args.clone()));
    }
    if let Some(provider) = ws_conversation::provider(&assistant.id) {
      let tools = self.tool_choice(&conversation.project, &conversation.folder, provider.reads_project_servers(), cx);
      let mut added = tools.added;
      // The app's own tools; a server the user named the same way keeps the name.
      if let Some(app) = cx.try_global::<crate::browser_tools::AppTools>() {
        // Their definitions are read with every request, so the app's own servers are given only to who turned them on.
        let own = conversation.app_tools.unwrap_or(self.settings.read(cx).preferences.app_tools);
        // One that an assistant opened gets no way to open more.
        if own && conversation.started_by.is_none() {
          added.entry(ws_browser_tools::THREADS_SERVER_NAME).or_insert_with(|| app.thread_server(&conversation.id));
        }
        // There is a web view to drive only on macOS.
        if cfg!(target_os = "macos") {
          // A user who set up the extension has assistants work in their own Chrome, so the built-in browser is not offered
          // beside it: with both, an assistant may pick the one that lacks the user's sign-ins.
          // Setting up the extension asked for the Chrome tools, so they need no second switch.
          match app.chrome_server() {
            Some(chrome) => drop(added.entry(ws_browser_tools::CHROME_SERVER_NAME).or_insert(chrome)),
            None if own => drop(added.entry(ws_browser_tools::SERVER_NAME).or_insert_with(|| app.server(&conversation.id))),
            None => {}
          }
        }
      }
      // Their definitions are part of what the assistant reads, so how many there are is noted.
      ws_activity::record("chat", || format!("the assistant is given {} tool servers", added.len()));
      arguments.extend(provider.tool_server_arguments(&tools.blocked, &added));
    }
    let protocol = ws_conversation::provider(&assistant.id).and_then(|provider| provider.protocol()).ok_or(tr("chatsAssistantShownFailed"))?;
    let protocol_resumes = protocol.waits_for_session();
    // A program that names its session first is asked to resume it by its protocol, not by an option.
    let flag = assistant.resume_flag.as_ref().filter(|_| !protocol_resumes);
    if let (Some(flag), Some(session)) = (flag, &conversation.session) {
      arguments.extend([flag.clone(), session.clone()]);
    }
    let opening = ws_conversation::Opening { folder: &conversation.folder, project: &conversation.project, session: conversation.session.as_deref() };
    let (arguments, opening) = protocol.launch(arguments, &opening);
    let program = Start::login_shell(&assistant.program, &arguments);
    let launch = Launch { project: conversation.project.clone(), kind: ProcessKind::Agent };
    let (program, mut environment) = self.launch_parts(Some(program), &launch, cx);
    // What the assistant's program needs to offer everything in a conversation. A value the user set for the project or for
    // the app stays as it is, so that a feature can still be turned off.
    let needed = ws_conversation::provider(&assistant.id).map_or(&[][..], |provider| provider.conversation_environment());
    for (name, value) in needed {
      if std::env::var_os(name).is_none() && !environment.iter().any(|(set, _)| set == name) {
        environment.push((name.to_string(), value.to_string()));
      }
    }
    // A session is kept with the account that started it, so the conversation stays on that one.
    if let (Some(account), Some(commands)) = (&conversation.account, &assistant.account) {
      let agents = &self.settings.read(cx).preferences.agents;
      let account = agents.account(account).ok_or(tr("chatsAccountConversation"))?;
      environment.push((commands.variable.clone(), account.folder().to_string_lossy().into_owned()));
    }
    let program = program.ok_or(tr("chatsNothingRun"))?;
    let relay = cx.try_global::<crate::background_chats::BackgroundChats>().map(|background| background.relayed(&conversation.id));
    Ok((Start { program, folder: conversation.folder.clone(), environment, relay, protocol }, opening))
  }

  /// Asks before deleting a conversation.
  pub(crate) fn confirm_remove_chat(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat) = (workspace.clone(), chat.clone());
      alert
        .centered_modal()
        .title(tr("chatsDeleteConversation"))
        .description(tr("chatsMessagesRemoved"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.remove_chat(&chat, window, cx));
          true
        })
    });
  }

  /// Asks once before deleting several conversations; a single one is asked about as anywhere else.
  pub(crate) fn confirm_remove_chats(&mut self, chats: Vec<Entity<Chat>>, window: &mut Window, cx: &mut Context<Self>) {
    if let [chat] = chats.as_slice() {
      return self.confirm_remove_chat(chat.clone(), window, cx);
    }
    let workspace = cx.entity();
    let title = SharedString::from(trf("threadsDeleteConversations", &[&chats.len()]));
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chats) = (workspace.clone(), chats.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("chatsMessagesRemoved"))
        .confirm()
        .ok_text(tr("commonDelete"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| {
            for chat in &chats {
              this.remove_chat(chat, window, cx);
            }
          });
          true
        })
    });
  }

  /// Leaves Settings to read an archived conversation, which stays archived.
  pub(crate) fn open_archived_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    self.show_chat(chat, window, cx);
  }

  /// Leaves the running turns of this window to the next version of the app.
  pub(crate) fn hand_over_chats(&mut self, cx: &mut Context<Self>) {
    for chat in &self.chats {
      chat.update(cx, |chat, cx| chat.hand_over(cx));
    }
  }

  /// Ends a conversation's process and deletes it.
  pub(super) fn remove_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let id = chat.read(cx).conversation.id.clone();
    // Read before it is deleted: it says which attached copies may go with it.
    let saved = ws_conversation::saved_text(&conversations_dir(), &id).unwrap_or_default();
    // Before it is deleted, so that a save in the background does not bring it back.
    chat.update(cx, |chat, _| chat.stop_saving());
    if let Err(error) = remove(&conversations_dir(), &id) {
      chat.update(cx, |chat, cx| chat.resume_saving(cx));
      window.push_notification(crate::failure(trf("chatsDeleteConversationFailed", &[&error])), cx);
      return;
    }
    // What its sessions used stays counted as the app's after the conversation is gone.
    if let Err(error) = ws_storage::retire_sessions(&ws_storage::data_dir(), chat.read(cx).conversation.sessions()) {
      ws_activity::error("usage", || format!("the sessions of the deleted conversation were not kept: {error}"));
    }
    // A move of work this thread is part of cannot go on without it.
    if self.combining.as_ref().is_some_and(|pending| pending.involves(chat)) {
      self.cancel_move(window, cx);
    }
    // The branch made for a name the user chose goes with the thread when no work ever reached it.
    let conversation = &chat.read(cx).conversation;
    let made = conversation.branch_named && conversation.branch.is_none() && conversation.adopted_at.is_none();
    if let Some(name) = conversation.branch_name.as_ref().filter(|_| made) {
      if ws_git::is_empty_branch(&conversation.folder, name) {
        if let Err(error) = ws_git::delete_branch(&conversation.folder, name) {
          ws_activity::error("git", || format!("the empty branch {name} was kept: {error}"));
        }
      }
    }
    let (folder, prefix) = (conversation.folder.clone(), crate::chat::checkpoint_prefix(&conversation.id));
    cx.background_executor()
      .spawn(async move {
        // A folder outside Git never had any.
        if ws_git::repository_root(&folder).is_ok() {
          if let Err(error) = ws_git::drop_checkpoints(&folder, &prefix) {
            ws_activity::error("git", || format!("the checkpoints of the deleted conversation were kept: {error}"));
          }
        }
      })
      .detach();
    let relay = chat.read(cx).relay_folder(cx);
    chat.update(cx, |chat, _| {
      // Nothing is left to name.
      chat.naming = None;
      chat.end_process();
    });
    cx.background_executor()
      .spawn(async move {
        let data = ws_storage::data_dir();
        let named = ws_storage::attachments_named_in(&data, &saved);
        let removed =
          ws_storage::remove_unreferenced_attachments(&data, named, |visit| ws_conversation::visit_saved_texts(&conversations_dir(), visit));
        if let Err(error) = removed {
          ws_activity::error("attachments", || format!("the attachments of the deleted conversation were kept: {error}"));
        }
      })
      .detach();
    // The output of its runs goes with the conversation; a relay that is still ending only costs the empty folder.
    if let Some(folder) = relay {
      let _ = std::fs::remove_dir_all(folder);
    }
    // Deleting the conversation on screen leads to the window of a new one, beside the column where the next one can be chosen.
    if self.shown_chat.as_ref() == Some(chat) {
      self.show_new_thread(window, cx);
    }
    self.chat_notices.forget(&id);
    // Dropping the entry also cancels its scheduled retry.
    self.issue_holds.remove(&id);
    self.report_holds.remove(&id);
    self.drop_side(&super::side_panel::SideOwner::Chat(id), cx);
    self.chats.retain(|other| other != chat);
    self.run_panel.take_if(|panel| panel == chat);
    self.chat_listeners.remove(&chat.entity_id());
    self.picked.chats.retain(|other| other != chat);
    cx.notify();
  }
}
