//! What a phone is shown, as it goes over the wire: the list of conversations and everything of one. The application and the paired
//! host of the tests both encode with this, so that what the mobile app is tested against is what it is sent.

use crate::Review;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use ws_conversation::{Conversation, Item, Request, Status, PLAN_TOOL, QUESTION_TOOL};
use ws_storage::{Automation, RunOutcome};

/// The most entries of a transcript sent with every look; earlier ones are asked for a page at a time.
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
pub fn status_name(status: Status) -> &'static str {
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

/// One line of the phone's list. `title` is the conversation's title as it is read.
pub fn summary(conversation: &Conversation, title: &str, project: &str) -> Value {
  let mut summary = json!({
    "id": conversation.id,
    "title": title,
    "project": project,
    "assistant": conversation.assistant,
    "status": status_name(conversation.board_status()),
    "updated": conversation.updated,
    "waiting": conversation.waiting.len(),
    // Names the requests, so that a phone tells a new one from one it has already reported without reading the conversation.
    "pending": conversation.waiting.iter().map(|request| &request.id).collect::<Vec<_>>(),
    "unseen": conversation.unseen,
    "pinned": conversation.pinned,
    "started": conversation.started(),
  });
  // What became of the work is only said when it holds, as the row of the computer says it: a finished conversation tells
  // whether its work reached the base, since one status stands for all of these.
  let done = conversation.board_status() == Status::Done;
  if let Some(number) = conversation.branch.as_ref().and_then(|branch| branch.pull_request) {
    summary["pull_request"] = number.into();
  }
  if conversation.discarded {
    summary["discarded"] = true.into();
  }
  if done && conversation.unmerged() {
    summary["unmerged"] = true.into();
  }
  if done && (conversation.delivered.is_some() || conversation.branch.as_ref().is_some_and(|branch| branch.merged)) {
    summary["merged"] = true.into();
  }
  summary
}

/// What a phone reviews of a request and what its answer is held against. A plan is sent whole beside its input.
pub fn review_of(request: &Request) -> Review {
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

/// An entry of the transcript, shortened where it can be long. `about` holds what the assistant said its commands are for.
pub(crate) fn item_value(position: usize, item: &Item, about: &BTreeMap<String, String>) -> Value {
  let mut item = item.clone();
  // Told to the phone, which then offers to load the whole of it.
  let mut cut = false;
  if let Item::Tool { summary, output, .. } = &mut item {
    for text in std::iter::once(summary).chain(output) {
      if text.chars().nth(DETAIL).is_some() {
        cut = true;
        *text = shortened(text, DETAIL);
      }
    }
  }
  let mut value = serde_json::to_value(&item).unwrap_or_default();
  value["position"] = position.into();
  if cut {
    value["cut"] = true.into();
  }
  // A described call is shown by its description, as on the computer.
  if let Item::Tool { id, .. } = &item {
    if let Some(about) = about.get(id) {
      value["about"] = shortened(about, DETAIL).into();
    }
  }
  value
}

/// Everything the phone shows of one conversation.
pub fn detail(conversation: &Conversation, title: &str, queued: &[String], project: &str) -> Value {
  let first = conversation.items.len().saturating_sub(ITEMS);
  let items: Vec<Value> =
    conversation.items.iter().enumerate().skip(first).map(|(position, item)| item_value(position, item, &conversation.about)).collect();
  let changes: Vec<Value> = conversation
    .current_turn()
    .and_then(|turn| conversation.turn_changes.get(&turn))
    .into_iter()
    .flat_map(|changes| &changes.files)
    .map(|file| json!({ "path": file.path, "added": file.added, "removed": file.removed }))
    .collect();
  let mut detail = json!({
    "summary": summary(conversation, title, project),
    "items": items,
    "earlier": first,
    "writing": conversation.writing,
    "queued": queued,
    "requests": conversation.waiting.iter().map(request_value).collect::<Vec<_>>(),
    "working": conversation.working,
    "branch": conversation.branch.as_ref().map(|branch| &branch.name),
    "changes": changes,
  });
  // Left out until the assistant has said which model answers.
  if !conversation.reported_model.is_empty() {
    detail["model"] = conversation.reported_model.clone().into();
  }
  detail
}

/// The projects, each as path and name, with the lines of the conversations.
pub fn overview(projects: impl IntoIterator<Item = (String, String)>, threads: Vec<Value>) -> Value {
  let projects: Vec<Value> = projects.into_iter().map(|(path, name)| json!({ "path": path, "name": name })).collect();
  json!({ "projects": projects, "threads": threads })
}

/// One scheduled task with its runs, the newest first. `openable` says whether the conversation of a run can still be shown.
pub fn automation(automation: &Automation, project: &str, agent: &str, now: u64, openable: impl Fn(&str) -> bool) -> Value {
  let state = if automation.running(now) {
    "running"
  } else if automation.completed {
    "completed"
  } else if !automation.enabled {
    "paused"
  } else if automation.due(now) {
    "due"
  } else {
    "scheduled"
  };
  let runs: Vec<Value> = automation
    .runs
    .iter()
    .rev()
    .map(|run| {
      let (outcome, reason) = match &run.outcome {
        RunOutcome::Running => ("running", ""),
        RunOutcome::Succeeded => ("succeeded", ""),
        RunOutcome::Failed(reason) => ("failed", reason.as_str()),
      };
      json!({
        "started": run.started,
        "ended": (run.ended != 0).then_some(run.ended),
        "outcome": outcome,
        "reason": reason,
        "attempt": run.attempt,
        "conversation": openable(&run.conversation).then_some(&run.conversation),
      })
    })
    .collect();
  let (hour, minute, weekday) = automation.wall().unwrap_or_default();
  json!({
    "id": automation.id,
    "name": automation.name,
    "prompt": automation.prompt,
    "project": automation.project,
    "project_name": project,
    "agent": automation.agent,
    "agent_name": agent,
    "once": automation.once,
    "every": automation.every,
    "time": format!("{hour:02}:{minute:02}"),
    "weekday": weekday,
    "zone": automation.zone,
    "enabled": automation.enabled,
    "completed": automation.completed,
    "state": state,
    "next_run": (automation.enabled && !automation.completed).then(|| automation.next_run()),
    "retry_at": (automation.retry_at != 0).then_some(automation.retry_at),
    "runs": runs,
  })
}

/// Everything the phone shows of the scheduled tasks: whether the computer runs them at all, its time zone, what a new one can
/// be made of, and the lines made by [`automation`]. Agents are id and name, projects path and name.
pub fn automations(
  on: bool,
  zone: &str,
  projects: impl IntoIterator<Item = (String, String)>,
  agents: impl IntoIterator<Item = (String, String)>,
  templates: Vec<Value>,
  automations: Vec<Value>,
) -> Value {
  let projects: Vec<Value> = projects.into_iter().map(|(path, name)| json!({ "path": path, "name": name })).collect();
  let agents: Vec<Value> = agents.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
  json!({ "on": on, "zone": zone, "projects": projects, "agents": agents, "templates": templates, "automations": automations })
}
