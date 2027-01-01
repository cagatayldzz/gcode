//! The lines an assistant writes, read as events, and the lines written back to it.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The most of a tool's output that is kept, in characters.
const OUTPUT_LIMIT: usize = 4_000;

/// How much of one usage window is used and when it starts over, in seconds since the epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
  pub used: f64,
  pub resets_at: u64,
}

/// The usage windows of the account.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
  pub five_hours: Option<Limit>,
  pub week: Option<Limit>,
}

/// A tool waiting for the user's permission.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Request {
  pub id: String,
  pub tool: String,
  pub summary: String,
  /// Sent back unchanged when the tool is allowed.
  pub input: Value,
  /// What the assistant offers to remember, so that the same thing is not asked again; null when it offers nothing.
  pub suggestions: Value,
}

/// A command typed after `/`, as the assistant itself lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
  pub name: String,
  pub description: String,
}

/// Work the assistant left running beside the conversation, such as a command or an agent, which goes on after its turn ends.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BackgroundTask {
  pub id: String,
  /// What the assistant says it is for.
  pub description: String,
  /// When it started, in seconds since the epoch.
  pub started: u64,
}

/// The tool by which the assistant asks the user a question.
pub const QUESTION_TOOL: &str = "AskUserQuestion";

/// The tool by which the assistant hands over its plan in plan mode.
pub const PLAN_TOOL: &str = "ExitPlanMode";

/// The name under which the app is asked before a tool changes a file.
const EDIT_GATE: &str = "edit-gate";

/// The tools that are held until it is this conversation's turn on their file.
const EDIT_TOOLS: &str = "Edit|MultiEdit|Write|NotebookEdit";

/// How long, in seconds, the assistant waits for the answer. The line for a file takes as long as the turns ahead of it.
const EDIT_WAIT_LIMIT: u64 = 24 * 60 * 60;

/// One question of a `QUESTION_TOOL` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
  pub text: String,
  /// Whether more than one option may be picked.
  pub several: bool,
  /// Each option as its label and what it means.
  pub options: Vec<(String, String)>,
}

/// The questions a request asks; none for a request of another tool.
pub fn questions_of(request: &Request) -> Vec<Question> {
  let list = |value: &Value, key: &str| value.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
  list(&request.input, "questions")
    .iter()
    .map(|question| Question {
      text: text(question, "question"),
      several: question.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
      options: list(question, "options").iter().map(|option| (text(option, "label"), text(option, "description"))).collect(),
    })
    .collect()
}

/// Something the assistant reported.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
  /// The session to resume later and the model in use.
  Started { session: String, model: String },
  /// More text of the reply being written.
  Delta(String),
  /// A finished block of the reply.
  Reply(String),
  /// More of the summary of what the assistant is thinking.
  Pondering(String),
  /// A finished block of that summary.
  Thought(String),
  /// A tool is being used.
  Tool { id: String, name: String, summary: String },
  /// What the assistant says the command of the tool with this id is for, in its own words.
  About { id: String, text: String },
  /// Everything that now runs in the background; it replaces what was reported before.
  Background(Vec<BackgroundTask>),
  /// What a tool returned.
  Output { id: String, text: String, failed: bool },
  /// The commands of the assistant, in answer to `initialize_line`.
  Commands(Vec<Command>),
  /// A turn began, under the name the program gives it.
  Turn(String),
  /// The turn was cut off before it could complete; its end follows.
  Interrupted,
  /// The program took the message of this submission, and may have named its turn.
  Accepted { submission: String, turn: Option<String> },
  /// Whether the session already has the message of this submission, as far as the program could tell.
  LookedUp { submission: String, found: bool },
  /// The size of the model's context, when the program says it apart from the end of a turn.
  Window(u64),
  /// A tool waits for permission.
  Permission(Request),
  /// A tool is about to change a file and waits to be let through.
  EditRequest { id: String, file: PathBuf },
  /// The assistant no longer waits for an answer to a request.
  Withdrawn(String),
  /// The tokens the conversation now takes of the model's context.
  Context(u64),
  /// What was used since the last report, for the running turn. A program that may repeat a report marks it with its running
  /// total, so that it is counted once.
  Spent { used: crate::TokenUse, mark: Option<u64> },
  /// The account's usage windows.
  Usage(Limits),
  /// A turn ended; `window` is the size of the model's context and `error` what went wrong.
  Finished {
    milliseconds: u64,
    window: Option<u64>,
    error: Option<String>,
    /// What the session has cost so far in US dollars, only when the program says so.
    cost: Option<f64>,
  },
  /// The process ended; the text is what it said on its error output.
  Closed(String),
  /// A line could not be written to the process; the text says why.
  Unwritable(String),
  /// What one line of a relayed run reported, and how much of its output is read with it. They are taken in at once, so that a
  /// hand over never splits a line.
  Line(Vec<Event>, u64),
}

/// The text of a field, or nothing.
fn text(value: &Value, key: &str) -> String {
  value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// One line saying what a tool call does: its command, file or pattern.
fn summary(input: &Value) -> String {
  let found = ["command", "file_path", "path", "pattern", "url", "query", "description", "prompt"]
    .iter()
    .find_map(|key| input.get(key).and_then(Value::as_str));
  found.map_or_else(|| input.to_string(), str::to_string).lines().next().unwrap_or_default().chars().take(200).collect()
}

/// A tool's result is a string or a list of text blocks.
fn output(content: &Value) -> String {
  let whole = match content {
    Value::String(text) => text.clone(),
    Value::Array(blocks) => blocks.iter().map(|block| text(block, "text")).collect::<Vec<_>>().join("\n"),
    _ => String::new(),
  };
  whole.chars().take(OUTPUT_LIMIT).collect()
}

/// One usage window of a limit report.
fn limit(windows: &Value, key: &str) -> Option<Limit> {
  let window = windows.get(key)?;
  Some(Limit { used: window.get("utilization")?.as_f64()?, resets_at: window.get("resetsAt").and_then(Value::as_u64).unwrap_or_default() })
}

/// Whether a turn's error says that the account has used up one of its limits, as the programs word it.
pub fn limit_reached(error: &str) -> bool {
  let error = error.to_lowercase();
  ["usage limit", "hit your limit", "hit your session limit", "hit your weekly limit"].iter().any(|said| error.contains(said))
}

/// The events one line carries. Lines that are not JSON (a shell profile may print) and kinds nothing is shown for give none.
pub fn parse(line: &str) -> Vec<Event> {
  let Ok(value) = serde_json::from_str::<Value>(line) else { return Vec::new() };
  // What a subagent says stays inside its tool call.
  if value.get("parent_tool_use_id").is_some_and(Value::is_string) {
    return Vec::new();
  }
  let blocks = value.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
  match text(&value, "type").as_str() {
    "system" if text(&value, "subtype") == "init" => vec![Event::Started { session: text(&value, "session_id"), model: text(&value, "model") }],
    // The program sends the whole list on every change, so a lost or repeated line cannot leave a finished task behind.
    "system" if text(&value, "subtype") == "background_tasks_changed" => {
      let tasks = value.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
      let task = |task: &Value| BackgroundTask {
        id: text(task, "task_id"),
        description: text(task, "description"),
        // Reported in milliseconds.
        started: task.get("start_time").and_then(Value::as_u64).unwrap_or_default() / 1000,
      };
      vec![Event::Background(tasks.iter().map(task).collect())]
    }
    "stream_event" => value
      .pointer("/event/delta")
      .and_then(|delta| match text(delta, "type").as_str() {
        "text_delta" => Some(Event::Delta(text(delta, "text"))),
        // Empty while the model's thinking is not shown.
        "thinking_delta" => Some(text(delta, "thinking")).filter(|thought| !thought.is_empty()).map(Event::Pondering),
        _ => None,
      })
      .into_iter()
      .collect(),
    "assistant" => {
      let mut events: Vec<Event> = blocks
        .iter()
        .filter_map(|block| match text(block, "type").as_str() {
          "text" => Some(Event::Reply(text(block, "text"))),
          "thinking" => Some(text(block, "thinking")).filter(|thought| !thought.is_empty()).map(Event::Thought),
          "tool_use" => {
            Some(Event::Tool { id: text(block, "id"), name: text(block, "name"), summary: summary(block.get("input").unwrap_or(&Value::Null)) })
          }
          _ => None,
        })
        .collect();
      // A command often comes with a few words on what it is for, which say more while it runs than the command does.
      events.extend(blocks.iter().filter(|block| text(block, "type") == "tool_use").filter_map(|block| {
        block.pointer("/input/command")?;
        let about = block.pointer("/input/description")?.as_str()?.to_string();
        Some(Event::About { id: text(block, "id"), text: about })
      }));
      if let Some(usage) = value.pointer("/message/usage") {
        let total = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"]
          .iter()
          .filter_map(|key| usage.get(key).and_then(Value::as_u64))
          .sum();
        events.push(Event::Context(total));
      }
      events
    }
    "user" => blocks
      .iter()
      .filter(|block| text(block, "type") == "tool_result")
      .map(|block| Event::Output {
        id: text(block, "tool_use_id"),
        text: output(block.get("content").unwrap_or(&Value::Null)),
        failed: block.get("is_error").and_then(Value::as_bool).unwrap_or(false),
      })
      .collect(),
    "control_request" if value.pointer("/request/callback_id").and_then(Value::as_str) == Some(EDIT_GATE) => {
      let input = value.pointer("/request/input/tool_input").cloned().unwrap_or_default();
      let file = ["file_path", "notebook_path"].iter().find_map(|key| input.get(key).and_then(Value::as_str)).unwrap_or_default();
      vec![Event::EditRequest { id: text(&value, "request_id"), file: file.into() }]
    }
    "control_request" => {
      let Some(request) = value.get("request").filter(|request| text(request, "subtype") == "can_use_tool") else { return Vec::new() };
      let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
      let suggestions = request.get("permission_suggestions").cloned().unwrap_or_default();
      let (id, tool) = (text(&value, "request_id"), text(request, "tool_name"));
      vec![Event::Permission(Request { id, tool, summary: summary(&input), input, suggestions })]
    }
    "control_response" => value
      .pointer("/response/response/commands")
      .and_then(Value::as_array)
      .map(|commands| {
        Event::Commands(commands.iter().map(|command| Command { name: text(command, "name"), description: text(command, "description") }).collect())
      })
      .into_iter()
      .collect(),
    "control_cancel_request" => vec![Event::Withdrawn(text(&value, "request_id"))],
    "rate_limit_event" => {
      let windows = value.pointer("/rate_limit_info/unifiedWindows").cloned().unwrap_or_default();
      vec![Event::Usage(Limits { five_hours: limit(&windows, "five_hour"), week: limit(&windows, "seven_day") })]
    }
    "result" => {
      let window = value
        .get("modelUsage")
        .and_then(Value::as_object)
        .and_then(|models| models.values().filter_map(|model| model.get("contextWindow").and_then(Value::as_u64)).max());
      let failed = value.get("is_error").and_then(Value::as_bool).unwrap_or(false);
      let error = failed.then(|| {
        let said = text(&value, "result");
        if said.is_empty() {
          text(&value, "subtype")
        } else {
          said
        }
      });
      let cost = value.get("total_cost_usd").and_then(Value::as_f64);
      // The result's `usage` is that of its own turn; `modelUsage` and the cost run over the whole process.
      let count = |key: &str| value.pointer(&format!("/usage/{key}")).and_then(Value::as_u64).unwrap_or_default();
      let used = crate::TokenUse {
        input: count("input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
        cache_read: count("cache_read_input_tokens"),
        output: count("output_tokens"),
        reasoning: 0,
      };
      // All zero is what a turn that never reached a model says as well as one that reported nothing, so it stays unknown.
      let spent = (used.total() > 0).then_some(Event::Spent { used, mark: None });
      let finished = Event::Finished { milliseconds: value.get("duration_ms").and_then(Value::as_u64).unwrap_or_default(), window, error, cost };
      spent.into_iter().chain([finished]).collect()
    }
    _ => Vec::new(),
  }
}

/// Whether a line only says that the assistant's program is still there. It is no progress of the turn, so a turn that reports
/// nothing else counts as quiet.
pub fn is_heartbeat(line: &str) -> bool {
  serde_json::from_str::<Value>(line).is_ok_and(|value| matches!(text(&value, "type").as_str(), "keep_alive" | "tool_progress"))
}

/// A message of the user.
pub fn user_line(message: &str) -> String {
  json!({ "type": "user", "message": { "role": "user", "content": message } }).to_string()
}

/// The answer to a permission request.
fn answer(id: &str, response: Value) -> String {
  json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": response } }).to_string()
}

/// Lets the tool of a request run with the input it asked for.
pub fn allow_line(request: &Request) -> String {
  answer(&request.id, json!({ "behavior": "allow", "updatedInput": request.input }))
}

/// Lets the tool run and has the assistant remember what it offered to, so that it does not ask again.
pub fn allow_always_line(request: &Request) -> String {
  answer(&request.id, json!({ "behavior": "allow", "updatedInput": request.input, "updatedPermissions": request.suggestions }))
}

/// The user's answers to the questions of the assistant, each as the question and the answer to it.
pub fn answers_line(request: &Request, answers: &[(String, String)]) -> String {
  let mut input = request.input.clone();
  if let Some(input) = input.as_object_mut() {
    let answers: serde_json::Map<String, Value> = answers.iter().map(|(question, answer)| (question.clone(), json!(answer))).collect();
    input.insert("answers".into(), Value::Object(answers));
  }
  answer(&request.id, json!({ "behavior": "allow", "updatedInput": input }))
}

/// Asks what the assistant offers, its commands among it, before any message, and to be asked before a file is changed.
pub fn initialize_line() -> String {
  let gate = json!([{ "matcher": EDIT_TOOLS, "hookCallbackIds": [EDIT_GATE], "timeout": EDIT_WAIT_LIMIT }]);
  json!({ "type": "control_request", "request_id": "initialize", "request": { "subtype": "initialize", "hooks": { "PreToolUse": gate } } })
    .to_string()
}

/// Lets the held tool go on as it would have without being held.
pub fn proceed_line(id: &str) -> String {
  answer(id, json!({}))
}

/// Turns the held tool down after a wait: the file is not as the assistant last read it, so it reads it again and makes its change
/// on top of the other conversation's.
pub fn reread_line(id: &str, file: &Path) -> String {
  let reason = format!(
    "Another conversation was changing {} and has finished now. Read the file again, then make your change on top of what is there. \
     Keep the other conversation's changes; if yours contradicts them, combine both and tell the user.",
    file.display()
  );
  answer(id, json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason } }))
}

/// Refuses the tool of a request.
pub fn deny_line(request: &Request) -> String {
  answer(&request.id, json!({ "behavior": "deny", "message": "The user did not allow this." }))
}

/// Asks the assistant to stop what it is doing; `number` tells one request from another.
pub fn interrupt_line(number: u64) -> String {
  json!({ "type": "control_request", "request_id": format!("interrupt-{number}"), "request": { "subtype": "interrupt" } }).to_string()
}
