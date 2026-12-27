//! What a window hands the paired phone: its projects and conversations as data, and the start of a new conversation.

use super::*;
use crate::assistants::{chosen, default_mode, named, unrestricted, Choice};
use crate::strings::tr;
use serde_json::{json, Value};
use ws_conversation::{Conversation, Item, Request, Status, PLAN_TOOL, QUESTION_TOOL};
use ws_remote::Review;

/// The most entries of a transcript sent to the phone; earlier ones stay on the computer.
const ITEMS: usize = 150;

/// The most characters of a tool step's summary or output sent to the phone, so that a long one does not slow every look.
const DETAIL: usize = 1_500;

/// The start of a text, marked when there is more.
fn shortened(text: &str, limit: usize) -> String {
  match text.char_indices().nth(limit) {
    Some((end, _)) => format!("{}…", &text[..end]),
    None => text.to_string(),
  }
}

/// The name of a status on the wire.
fn status_name(status: Status) -> &'static str {
  match status {
    Status::Draft => "draft",
    Status::Working => "working",
    Status::Approval => "approval",
    Status::Changed => "changed",
    Status::PullRequest => "pull_request",
    Status::Done => "done",
    Status::Chat => "open",
  }
}

/// One line of the phone's list.
pub(crate) fn summary(conversation: &Conversation, project: &str) -> Value {
  json!({
    "id": conversation.id,
    "title": crate::mentions::readable_title(&conversation.title),
    "project": project,
    "assistant": conversation.assistant,
    "status": status_name(conversation.board_status()),
    "updated": conversation.updated,
    "waiting": conversation.waiting.len(),
    "unseen": conversation.unseen,
    "pinned": conversation.pinned,
  })
}

/// What a phone reviews of a request and what its answer is held against. A plan is sent whole beside its input.
pub(crate) fn review_of(request: &Request) -> Review {
  Review::new(&request.id, &request.tool, &request.input, &request.suggestions, request.tool == PLAN_TOOL)
}

/// A request that waits, with what the phone needs to show it.
fn request_value(request: &Request) -> Value {
  let plan = request.input.get("plan").and_then(Value::as_str).unwrap_or_default();
  let kind = match request.tool.as_str() {
    QUESTION_TOOL => "question",
    PLAN_TOOL => "plan",
    _ => "permission",
  };
  let questions: Vec<Value> = ws_conversation::questions_of(request)
    .into_iter()
    .map(|question| {
      let options: Vec<Value> =
        question.options.into_iter().map(|(label, description)| json!({ "label": label, "description": description })).collect();
      json!({ "text": question.text, "several": question.several, "options": options })
    })
    .collect();
  // The input is what is agreed to. A long one is cut here and marked, and the phone asks for the rest before it can agree.
  let review = review_of(request);
  json!({
    "id": request.id,
    "kind": kind,
    "tool": request.tool,
    "summary": request.summary,
    "detail": review.preview(),
    "complete": review.complete(),
    "desktop": review.desktop_only(),
    "revision": review.revision(),
    "plan": plan,
    "questions": questions,
  })
}

/// An entry of the transcript, shortened where it can be long.
fn item_value(position: usize, item: &Item) -> Value {
  let mut item = item.clone();
  if let Item::Tool { summary, output, .. } = &mut item {
    *summary = shortened(summary, DETAIL);
    if let Some(output) = output {
      *output = shortened(output, DETAIL);
    }
  }
  let mut value = serde_json::to_value(item).unwrap_or_default();
  value["position"] = position.into();
  value
}

/// Everything the phone shows of one conversation.
pub(crate) fn detail(conversation: &Conversation, queued: &[String], project: &str) -> Value {
  let first = conversation.items.len().saturating_sub(ITEMS);
  let items: Vec<Value> = conversation.items.iter().enumerate().skip(first).map(|(position, item)| item_value(position, item)).collect();
  let changes: Vec<Value> = conversation
    .current_turn()
    .and_then(|turn| conversation.turn_changes.get(&turn))
    .into_iter()
    .flat_map(|changes| &changes.files)
    .map(|file| json!({ "path": file.path, "added": file.added, "removed": file.removed }))
    .collect();
  json!({
    "summary": summary(conversation, project),
    "items": items,
    "earlier": first,
    "writing": conversation.writing,
    "queued": queued,
    "requests": conversation.waiting.iter().map(request_value).collect::<Vec<_>>(),
    "working": conversation.working,
    "branch": conversation.branch.as_ref().map(|branch| &branch.name),
    "changes": changes,
  })
}

// What a window holds, for the phone.
impl Workspace {
  /// The name a conversation's project goes by.
  pub(crate) fn remote_project_name(&self, path: &Path) -> String {
    if path == super::navigator::threads_dir() {
      return String::new();
    }
    let chosen = self.projects.projects.iter().find(|project| project.path == path).and_then(|project| project.name.clone());
    chosen.unwrap_or_else(|| path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
  }

  /// The projects the window lists, as path and name.
  pub(crate) fn remote_projects(&self) -> Vec<(String, String)> {
    let listed = self.projects.projects.iter().filter(|project| project.listed && project.path.is_dir());
    listed.map(|project| (project.path.to_string_lossy().into_owned(), self.remote_project_name(&project.path))).collect()
  }

  /// The conversations of the window.
  pub(crate) fn remote_chats(&self) -> &[Entity<crate::chat::Chat>] {
    &self.chats
  }

  /// Starts a conversation with the assistant chosen for the app, without changing what the window shows. Returns its id.
  pub(crate) fn remote_start(&mut self, project: PathBuf, message: String, window: &mut Window, cx: &mut Context<Self>) -> Result<String, String> {
    let agents = self.settings.read(cx).preferences.agents.clone();
    let assistant = chosen(&agents).filter(|(assistant, _)| agents.chat && !assistant.chat.is_empty());
    let Some((assistant, account)) = assistant else { return Err(tr("remoteNoAssistant").to_string()) };
    let provider = agents.provider(&assistant.id);
    let name_of = |choices: &[Choice], name: &str| named(choices, name).map(|at| choices[at].name.clone());
    let mut conversation = Conversation::new(project.clone(), project.clone(), &assistant.id);
    conversation.model = name_of(&assistant.models, &provider.model);
    conversation.effort = name_of(&assistant.efforts, &provider.effort);
    conversation.mode = default_mode(&assistant, &agents).map(|at| assistant.modes[at].name.clone());
    conversation.account = account;
    // Nobody may be at the computer, so what was not agreed to is reported instead of asked for.
    let unrestricted = unrestricted(&assistant.modes, conversation.mode.as_deref());
    if crate::trust_gate::needed(&self.settings.read(cx).trust, &project, &project, unrestricted).is_some() {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    let id = conversation.id.clone();
    let chat = self.add_chat(conversation, window, cx);
    chat.update(cx, |chat, cx| chat.send(message.clone(), cx));
    self.name_chat(&chat, message, cx);
    cx.notify();
    Ok(id)
  }
}
