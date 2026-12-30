//! The terminal a window starts to go on with a conversation. It runs only the assistant's program, resuming its session, so
//! it ends when the program does and nothing unrelated ever runs in it.

use super::*;
use crate::{chat::Chat, strings::tr};
use ws_conversation::Start;

// Starting the terminal of a conversation.
impl Workspace {
  /// The command that resumes the conversation's session in a terminal, with the options its chat process is given apart from
  /// the app's own tools. `None` when its program cannot resume one or has not named a session.
  pub(crate) fn resume_in_terminal(&self, chat: &Entity<Chat>, cx: &App) -> Option<(String, Vec<String>)> {
    let chat = chat.read(cx);
    let conversation = &chat.conversation;
    let assistant = chat.assistant(cx)?;
    let provider = ws_conversation::provider(&assistant.id)?;
    let session = conversation.session.as_deref()?;
    let mut options = crate::assistants::folder_instructions(&assistant);
    let chosen = [(&assistant.models, &conversation.model), (&assistant.modes, &conversation.mode), (&assistant.efforts, &conversation.effort)];
    for (choices, name) in chosen {
      let choice = name.as_ref().and_then(|name| choices.iter().find(|choice| &choice.name == name));
      options.extend(choice.into_iter().flat_map(|choice| choice.args.clone()));
    }
    // What the project may not start stays off, as in the chat.
    let tools = self.tool_choice(&conversation.project, &conversation.folder, provider.reads_project_servers(), cx);
    options.extend(provider.tool_server_arguments(&tools.blocked, &tools.added));
    let opening = ws_conversation::Opening { folder: &conversation.folder, project: &conversation.project, session: Some(session) };
    let arguments = provider.terminal_arguments(session, options, &opening)?;
    Some(Start::login_shell(&assistant.program, &arguments))
  }

  /// The added account the conversation is kept with, as the variable that signs its program in. An error means the account is
  /// gone, so the session cannot be found.
  pub(crate) fn resume_account(&self, chat: &Entity<Chat>, cx: &App) -> Result<Option<(String, String)>, String> {
    let chat = chat.read(cx);
    let Some(account) = &chat.conversation.account else { return Ok(None) };
    let commands = chat.assistant(cx).and_then(|assistant| assistant.account.clone());
    let Some(commands) = commands else { return Ok(None) };
    let agents = &self.settings.read(cx).preferences.agents;
    let account = agents.account(account).ok_or_else(|| tr("chatsAccountConversation").to_string())?;
    Ok(Some((commands.variable, account.folder().to_string_lossy().into_owned())))
  }

  /// Ends the chat's process and resumes its session in a new tab behind the one in use.
  pub(crate) fn start_continuation(
    &mut self,
    chat: &Entity<Chat>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Entity<crate::terminal::Terminal>, String> {
    let project = chat.read(cx).conversation.project.clone();
    let folder = chat.read(cx).conversation.folder.clone();
    self.tab_room(&project)?;
    let (program, mut arguments) = self.resume_in_terminal(chat, cx).ok_or_else(|| tr("continuationUnsupported").to_string())?;
    let program = match self.resume_account(chat, cx)? {
      // A terminal takes its variables from the launch, so the account is named in front of the program.
      Some((variable, value)) => {
        arguments.splice(0..0, [format!("{variable}={value}"), program]);
        "/usr/bin/env".to_string()
      }
      None => program,
    };
    chat.update(cx, |chat, cx| chat.leave_for_terminal(cx));
    let launch = Launch { project: project.clone(), kind: ProcessKind::Agent };
    let what = chat.read(cx).assistant(cx).map_or_else(String::new, |assistant| assistant.name.clone());
    let terminal = self
      .start_program_for(project.clone(), folder, Some((program, arguments)), launch, &what, window, cx)
      .ok_or_else(|| tr("remoteTerminalFailed").to_string())?;
    self.terminal_tabs.entry(project).or_insert_with(Arrangement::new).add_tab_behind(terminal.clone());
    cx.notify();
    Ok(terminal)
  }
}
