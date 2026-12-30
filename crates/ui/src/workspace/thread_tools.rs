//! What an assistant does with conversations of its own: it opens them beside the user's, lists them and reads their answers.

use super::*;
use serde_json::Value;

/// How many conversations opened by one may be at work at once, so that a mistaken loop cannot use up the account's limit.
pub(crate) const WORKING_LIMIT: usize = 5;

// It lives here and not beside the browser tools because this module is built wherever the tools' socket is, and those only on macOS.
/// The window that has the conversation, and its workspace.
pub(super) fn window_of(conversation: &str, cx: &App) -> Option<(AnyWindowHandle, Entity<Workspace>)> {
  cx.windows().into_iter().find_map(|handle| {
    let root = handle.downcast::<gpui_kit::base::Root>()?.read(cx).ok()?;
    let workspace = root.view().clone().downcast::<Workspace>().ok()?;
    let has = workspace.read(cx).chats.iter().any(|chat| chat.read(cx).conversation.id == conversation);
    has.then_some((handle, workspace))
  })
}

/// Runs a conversation tool of `conversation`'s assistant in the window that has the conversation.
pub(crate) fn run_thread_call(conversation: &str, tool: &str, input: &Value, cx: &mut App) -> Result<String, String> {
  let (window, workspace) = window_of(conversation, cx).ok_or("The conversation is not open in the app.")?;
  let text = |key: &str| input.get(key).and_then(Value::as_str);
  window
    .update(cx, |_, window, cx| {
      workspace.update(cx, |this, cx| match tool {
        ws_browser_tools::START_THREAD => this.agent_start_thread(conversation, text("prompt").unwrap_or_default(), text("project"), window, cx),
        ws_browser_tools::LIST_THREADS => Ok(this.agent_list_threads(conversation, cx)),
        ws_browser_tools::READ_THREAD => this.agent_read_thread(conversation, text("id").ok_or("`id` is missing.")?, cx),
        _ => Err(format!("Unknown tool: {tool}")),
      })
    })
    .map_err(|_| "The window is gone.".to_string())?
}

/// One word or two for how far a conversation is.
fn state_of(conversation: &ws_conversation::Conversation) -> &'static str {
  if !conversation.waiting.is_empty() {
    "waiting for the user"
  } else if conversation.working {
    "working"
  } else {
    "finished its turn"
  }
}

impl Workspace {
  /// Opens a conversation for the assistant of `parent`, in `project` when one is named, and sends it `prompt`. The screen stays
  /// where the user has it.
  fn agent_start_thread(
    &mut self,
    parent: &str,
    prompt: &str,
    project: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<String, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
      return Err("`prompt` is empty.".into());
    }
    // The assistant must not start reading files while a switch is replacing them.
    if self.switching_branch.is_some() {
      return Err("The project is switching branches; try again in a moment.".into());
    }
    let from = self.chats.iter().find(|chat| chat.read(cx).conversation.id == parent).ok_or("The conversation is not open in the app.")?;
    let from = &from.read(cx).conversation;
    if from.started_by.is_some() {
      return Err("A conversation opened by an assistant cannot open more.".into());
    }
    let working = self.chats.iter().map(|chat| &chat.read(cx).conversation);
    if working.filter(|other| other.working && other.started_by.as_deref() == Some(parent)).count() >= WORKING_LIMIT {
      return Err(format!("{WORKING_LIMIT} of your conversations are still at work; wait for one to finish."));
    }
    let mut conversation = from.offshoot();
    // Another project is worked on in its own folder, never in the asking conversation's worktree.
    if let Some(wanted) = project.map(str::trim).filter(|wanted| !wanted.is_empty()) {
      let projects: Vec<_> = self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
      let path = ws_browser_tools::find_project(&projects, wanted)?;
      if path != conversation.project {
        (conversation.project, conversation.folder) = (path.to_path_buf(), path.to_path_buf());
      }
    }
    // A worktree that is gone leaves the project's own folder.
    if !conversation.folder.is_dir() {
      conversation.folder = conversation.project.clone();
    }
    if !self.enabled_assistants(&conversation.project, cx).iter().any(|assistant| assistant.id == conversation.assistant) {
      return Err("This assistant is turned off for the project.".into());
    }
    let id = conversation.id.clone();
    let chat = self.add_chat(conversation, window, cx);
    // Nothing is started that the user would first have to agree to: the message would only wait unseen.
    if chat.read(cx).permission_needed(cx).is_some() {
      self.remove_chat(&chat, window, cx);
      return Err("The user has not agreed to start an assistant here yet.".into());
    }
    chat.update(cx, |chat, cx| chat.send(prompt.to_string(), cx));
    self.name_chat(&chat, prompt.to_string(), cx);
    self.check_bases(cx);
    cx.notify();
    Ok(format!("Started conversation {id}."))
  }

  /// The conversations `parent` opened, one per line.
  fn agent_list_threads(&self, parent: &str, cx: &App) -> String {
    let lines: Vec<String> = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.started_by.as_deref() == Some(parent))
      .map(|conversation| format!("{} [{}] {}", conversation.id, state_of(conversation), conversation.title))
      .collect();
    if lines.is_empty() {
      "You have opened no conversation.".into()
    } else {
      lines.join("\n")
    }
  }

  /// The state and latest answer of a conversation `parent` opened; others are not its to read.
  fn agent_read_thread(&self, parent: &str, id: &str, cx: &App) -> Result<String, String> {
    let conversation = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .find(|conversation| conversation.id == id && conversation.started_by.as_deref() == Some(parent))
      .ok_or("You opened no conversation with this id.")?;
    let answer = conversation.latest_answer();
    let answer = if answer.is_empty() { "No answer yet." } else { &answer };
    Ok(format!("State: {}\n\n{answer}", state_of(conversation)))
  }
}
