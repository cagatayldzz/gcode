//! The JSON-RPC lines of an app server, read as events and written back to it. Nothing is kept between lines: what an answer
//! needs is carried in the request itself, so that a later version of the app can take over a running turn.

use super::{Opening, Protocol};
use crate::{Event, Limit, Limits, Request, QUESTION_TOOL};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The most of a tool's output that is kept, in characters.
const OUTPUT_LIMIT: usize = 4_000;

/// The ids of the requests the app makes; they tell its answers apart.
const INITIALIZE_ID: &str = "initialize";
const THREAD_ID: &str = "thread";
const TURN_ID: &str = "turn";

/// Put before the name of a submission in the id of the request that starts its turn, and of the one that looks it up.
const TURN_PREFIX: &str = "turn-";
const LOOKUP_PREFIX: &str = "lookup-";

/// How many of the newest turns are searched for a message that was not confirmed.
const LOOKUP_TURNS: u32 = 20;

/// The option of the assistant list that carries the instructions for the shared folder.
const INSTRUCTIONS_OPTION: &str = "--developer-instructions";

/// The option that carries the allowed tool servers to [`AppServerProtocol::launch`].
pub(super) const SERVERS_OPTION: &str = "--mcp-servers";

/// The setting that carries how hard the model may think.
const EFFORT_SETTING: &str = "model_reasoning_effort=";

/// The protocol of the app server.
#[derive(Debug)]
pub struct AppServerProtocol;

// Every line is one JSON-RPC message without the version field.
impl Protocol for AppServerProtocol {
  fn parse(&self, line: &str) -> Vec<Event> {
    parse(line)
  }

  fn is_heartbeat(&self, _: &str) -> bool {
    false
  }

  fn initialize_line(&self) -> String {
    let client = json!({ "name": ws_product::slug(), "title": ws_product::NAME, "version": env!("CARGO_PKG_VERSION") });
    json!({ "id": INITIALIZE_ID, "method": "initialize", "params": { "clientInfo": client } }).to_string()
  }

  /// The options of the assistant list are those of the program's terminal; the server takes them as settings of its thread.
  fn launch(&self, arguments: Vec<String>, opening: &Opening) -> (Vec<String>, Vec<String>) {
    let (mut kept, mut params, mut config) = (Vec::new(), Map::new(), Map::new());
    let mut words = arguments.into_iter();
    while let Some(word) = words.next() {
      let key = match word.as_str() {
        "--model" => "model",
        "--sandbox" => "sandbox",
        "--ask-for-approval" => "approvalPolicy",
        INSTRUCTIONS_OPTION => "developerInstructions",
        "--dangerously-bypass-approvals-and-sandbox" => {
          params.insert("sandbox".into(), "danger-full-access".into());
          params.insert("approvalPolicy".into(), "never".into());
          continue;
        }
        SERVERS_OPTION => {
          if let Some(servers) = words.next().and_then(|text| serde_json::from_str(&text).ok()) {
            config.insert("mcp_servers".into(), servers);
          }
          continue;
        }
        "-c" => {
          match words.next() {
            Some(setting) => match setting.strip_prefix(EFFORT_SETTING) {
              Some(level) => drop(config.insert("model_reasoning_effort".into(), level.into())),
              None => kept.extend([word, setting]),
            },
            None => kept.push(word),
          }
          continue;
        }
        _ => {
          kept.push(word);
          continue;
        }
      };
      if let Some(value) = words.next() {
        params.insert(key.into(), value.into());
      }
    }
    config.insert("projects".into(), untrusted(opening));
    params.insert("config".into(), Value::Object(config));
    params.insert("cwd".into(), opening.folder.display().to_string().into());
    let method = match opening.session {
      Some(session) => {
        params.insert("threadId".into(), session.into());
        // The app has its own transcript; the earlier turns would only make a long line.
        params.insert("excludeTurns".into(), true.into());
        "thread/resume"
      }
      None => "thread/start",
    };
    let thread = json!({ "id": THREAD_ID, "method": method, "params": params }).to_string();
    (kept, vec![self.initialize_line(), json!({ "method": "initialized" }).to_string(), thread])
  }

  fn waits_for_session(&self) -> bool {
    true
  }

  fn address(&self, line: String, session: Option<&str>, turn: Option<&str>) -> Option<String> {
    let Ok(mut value) = serde_json::from_str::<Value>(&line) else { return Some(line) };
    let method = value.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
    if !["turn/start", "turn/interrupt", "thread/turns/list"].contains(&method.as_str()) {
      return Some(line);
    }
    value["params"]["threadId"] = session?.into();
    // A turn that has not begun yet cannot be named; the stall watch ends the process then.
    if method == "turn/interrupt" {
      value["params"]["turnId"] = turn?.into();
    }
    Some(value.to_string())
  }

  fn user_line(&self, message: &str, submission: &str) -> String {
    let input = json!([{ "type": "text", "text": message }]);
    let params = json!({ "threadId": "", "input": input, "clientUserMessageId": submission });
    json!({ "id": format!("{TURN_PREFIX}{submission}"), "method": "turn/start", "params": params }).to_string()
  }

  fn lookup_line(&self, submission: &str) -> Option<String> {
    let params = json!({ "threadId": "", "itemsView": "full", "limit": LOOKUP_TURNS, "sortDirection": "desc" });
    Some(json!({ "id": format!("{LOOKUP_PREFIX}{submission}"), "method": "thread/turns/list", "params": params }).to_string())
  }

  fn interrupt_line(&self, number: u64) -> String {
    json!({ "id": format!("interrupt-{number}"), "method": "turn/interrupt", "params": {} }).to_string()
  }

  fn allow_line(&self, request: &Request) -> String {
    decision(request, true, false)
  }

  fn allow_always_line(&self, request: &Request) -> String {
    decision(request, true, true)
  }

  fn deny_line(&self, request: &Request) -> String {
    decision(request, false, false)
  }

  fn answers_line(&self, request: &Request, answers: &[(String, String)]) -> String {
    // The server knows each question by an id, the app by its words.
    let answers: Map<String, Value> = answers
      .iter()
      .filter_map(|(question, answer)| {
        let id = request.input.pointer("/ids")?.get(question)?.as_str()?;
        Some((id.to_string(), json!({ "answers": [answer] })))
      })
      .collect();
    respond(request, json!({ "answers": answers }))
  }

  // No tool is held before it changes a file, so there is nothing to let go on or to turn down.
  fn proceed_line(&self, _: &str) -> String {
    String::new()
  }

  fn reread_line(&self, _: &str, _: &Path) -> String {
    String::new()
  }

  fn session_lost(&self, error: &str) -> bool {
    error.contains("no rollout found") || error.contains("thread not found")
  }
}

/// The settings that keep the project's own configuration from loading. A thread that may write would otherwise mark the folder
/// as trusted and start the tool servers and hooks the project names, which the user never allowed here.
fn untrusted(opening: &Opening) -> Value {
  let mut folders: Vec<PathBuf> = Vec::new();
  for folder in [opening.folder, opening.project] {
    let real = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
    // Trust is looked up for the folder and for the root of its repository.
    let roots: Vec<PathBuf> = real.ancestors().filter(|above| above.join(".git").exists()).map(Path::to_path_buf).collect();
    folders.extend([folder.to_path_buf(), real]);
    folders.extend(roots);
  }
  Value::Object(folders.iter().map(|folder| (folder.display().to_string(), json!({ "trust_level": "untrusted" }))).collect())
}

/// The options of a conversation as the program's terminal takes them: instructions and tool servers become settings, and
/// the project's own configuration stays off, as it does for a conversation.
pub(super) fn terminal_options(arguments: Vec<String>, opening: &Opening) -> Vec<String> {
  let mut words = arguments.into_iter();
  let mut options = Vec::new();
  while let Some(word) = words.next() {
    match word.as_str() {
      INSTRUCTIONS_OPTION => {
        if let Some(text) = words.next() {
          options.extend(["-c".to_string(), format!("developer_instructions={}", toml(&text.into()))]);
        }
      }
      SERVERS_OPTION => {
        if let Some(servers) = words.next().and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
          options.extend(["-c".to_string(), format!("mcp_servers={}", toml(&servers))]);
        }
      }
      _ => options.push(word),
    }
  }
  options.extend(["-c".to_string(), format!("projects={}", toml(&untrusted(opening)))]);
  options
}

/// A value written as TOML, which is what a setting on the command line is read as. JSON's strings are valid there; its
/// objects are not, and TOML has no null.
fn toml(value: &Value) -> String {
  match value {
    Value::Object(map) => {
      let pairs: Vec<String> =
        map.iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| format!("{} = {}", Value::from(key.as_str()), toml(value))).collect();
      format!("{{{}}}", pairs.join(", "))
    }
    Value::Array(values) => format!("[{}]", values.iter().filter(|value| !value.is_null()).map(toml).collect::<Vec<_>>().join(", ")),
    value => value.to_string(),
  }
}

/// The answer to a request of the server, which is matched by the id it came with.
fn respond(request: &Request, result: Value) -> String {
  let id: Value = serde_json::from_str(&request.id).unwrap_or_else(|_| request.id.clone().into());
  json!({ "id": id, "result": result }).to_string()
}

/// The user's decision, in the shape the kind of request takes.
fn decision(request: &Request, allowed: bool, always: bool) -> String {
  let result = match request.input.get("method").and_then(Value::as_str).unwrap_or_default() {
    "item/permissions/requestApproval" => {
      let granted = if allowed { request.input.get("permissions").cloned().unwrap_or_default() } else { json!({}) };
      json!({ "permissions": granted, "scope": if always { "session" } else { "turn" } })
    }
    "mcpServer/elicitation/request" => match allowed {
      true => json!({ "action": "accept", "content": {} }),
      false => json!({ "action": "decline" }),
    },
    // A question that is turned down is answered with nothing.
    "item/tool/requestUserInput" => json!({ "answers": {} }),
    _ => {
      let word = match (allowed, always) {
        (true, true) => "acceptForSession",
        (true, false) => "accept",
        (false, _) => "decline",
      };
      json!({ "decision": word })
    }
  };
  respond(request, result)
}

/// The text of a field, or nothing.
fn text(value: &Value, key: &str) -> String {
  value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// The entries of a list field.
fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
  value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The start of a long text.
fn shortened(text: &str) -> String {
  text.chars().take(OUTPUT_LIMIT).collect()
}

/// The events one line carries.
fn parse(line: &str) -> Vec<Event> {
  let Ok(value) = serde_json::from_str::<Value>(line) else { return Vec::new() };
  let null = Value::Null;
  let params = value.get("params").unwrap_or(&null);
  match (value.get("method").and_then(Value::as_str), value.get("id")) {
    (Some(method), Some(id)) => asked(method, id.to_string(), params),
    (Some(method), None) => told(method, params),
    (None, Some(id)) => answered(id.as_str().unwrap_or_default(), &value),
    (None, None) => Vec::new(),
  }
}

/// The answer to a request of the app.
fn answered(id: &str, value: &Value) -> Vec<Event> {
  if let Some(submission) = id.strip_prefix(LOOKUP_PREFIX) {
    // A history that cannot be read says nothing, and the message goes as the user asked.
    let turns = value.pointer("/result/data").and_then(Value::as_array);
    let found = turns.into_iter().flatten().flat_map(|turn| list(turn, "items")).any(|item| text(item, "clientId") == submission);
    return vec![Event::LookedUp { submission: submission.to_string(), found }];
  }
  if let Some(error) = value.get("error") {
    // Only these end the turn; a refused interrupt leaves it running. A turn started by an earlier version has the bare id.
    if ![INITIALIZE_ID, THREAD_ID, TURN_ID].contains(&id) && !id.starts_with(TURN_PREFIX) {
      return Vec::new();
    }
    return vec![Event::Finished { milliseconds: 0, window: None, error: Some(text(error, "message")), cost: None }];
  }
  if let Some(submission) = id.strip_prefix(TURN_PREFIX) {
    let turn = value.pointer("/result/turn/id").and_then(Value::as_str).map(str::to_string);
    return vec![Event::Accepted { submission: submission.to_string(), turn }];
  }
  let session = value.pointer("/result/thread/id").and_then(Value::as_str);
  match (id, session) {
    (THREAD_ID, Some(session)) => {
      let model = value.pointer("/result/model").and_then(Value::as_str).unwrap_or_default();
      vec![Event::Started { session: session.to_string(), model: model.to_string() }]
    }
    _ => Vec::new(),
  }
}

/// Something the server waits for an answer to.
fn asked(method: &str, id: String, params: &Value) -> Vec<Event> {
  let mut input = params.clone();
  if !input.is_object() {
    input = json!({});
  }
  input["method"] = method.into();
  let reason = || text(params, "reason");
  // Named after its server, so that "always allow" holds for that server only.
  let server = format!("mcp:{}", text(params, "serverName"));
  let (tool, summary) = match method {
    "item/commandExecution/requestApproval" => ("Bash", Some(text(params, "command")).filter(|command| !command.is_empty()).unwrap_or_else(reason)),
    "item/fileChange/requestApproval" => ("Edit", Some(reason()).filter(|reason| !reason.is_empty()).unwrap_or_else(|| "Change files".into())),
    "item/permissions/requestApproval" => ("Permissions", Some(reason()).filter(|reason| !reason.is_empty()).unwrap_or_else(|| "More access".into())),
    "mcpServer/elicitation/request" => (server.as_str(), text(params, "message")),
    "item/tool/requestUserInput" => {
      let mut ids = Map::new();
      let questions: Vec<Value> = list(params, "questions")
        .iter()
        .map(|question| {
          ids.insert(text(question, "question"), text(question, "id").into());
          json!({ "question": text(question, "question"), "multiSelect": false, "options": list(question, "options") })
        })
        .collect();
      input["questions"] = questions.into();
      input["ids"] = ids.into();
      (QUESTION_TOOL, "A question".into())
    }
    _ => return Vec::new(),
  };
  let summary = summary.lines().next().unwrap_or_default().chars().take(200).collect();
  vec![Event::Permission(Request { id, tool: tool.into(), summary, input, suggestions: Value::Null })]
}

/// Something the server reports on its own.
fn told(method: &str, params: &Value) -> Vec<Event> {
  let null = Value::Null;
  let item = params.get("item").unwrap_or(&null);
  match method {
    "turn/started" => params.pointer("/turn/id").and_then(Value::as_str).map(|id| Event::Turn(id.to_string())).into_iter().collect(),
    "item/agentMessage/delta" => vec![Event::Delta(text(params, "delta"))],
    "item/reasoning/summaryTextDelta" => vec![Event::Pondering(text(params, "delta"))],
    "item/started" => tools(item),
    "item/completed" => completed(item),
    "thread/tokenUsage/updated" => {
      let used = params.pointer("/tokenUsage/last/totalTokens").and_then(Value::as_u64).map(Event::Context);
      let window = params.pointer("/tokenUsage/modelContextWindow").and_then(Value::as_u64).map(Event::Window);
      let count = |key: &str| params.pointer(&format!("/tokenUsage/last/{key}")).and_then(Value::as_u64).unwrap_or_default();
      // This program counts what was cached inside the input, and the reasoning inside the output.
      let (input, cached) = (count("inputTokens"), count("cachedInputTokens"));
      let spent = crate::TokenUse {
        input: input.saturating_sub(cached),
        cache_write: 0,
        cache_read: cached,
        output: count("outputTokens"),
        reasoning: count("reasoningOutputTokens"),
      };
      let mark = params.pointer("/tokenUsage/total/totalTokens").and_then(Value::as_u64);
      let spent = (spent.total() > 0).then_some(Event::Spent { used: spent, mark });
      used.into_iter().chain(window).chain(spent).collect()
    }
    "account/rateLimits/updated" => {
      let window = |name: &str| {
        let window = params.get("rateLimits")?.get(name)?;
        let used = window.get("usedPercent")?.as_f64()? / 100.;
        Some(Limit { used, resets_at: window.get("resetsAt").and_then(Value::as_u64).unwrap_or_default() })
      };
      let limits = Limits { five_hours: window("primary"), week: window("secondary") };
      // An account without windows reports them empty, which must not clear what is known.
      Some(limits).filter(|limits| *limits != Limits::default()).map(Event::Usage).into_iter().collect()
    }
    "serverRequest/resolved" => params.get("requestId").map(|id| Event::Withdrawn(id.to_string())).into_iter().collect(),
    "turn/completed" => {
      let turn = params.get("turn").unwrap_or(&null);
      let status = text(turn, "status");
      let failed = status == "failed";
      let error = failed.then(|| turn.pointer("/error/message").and_then(Value::as_str).unwrap_or("The turn failed.").to_string());
      let milliseconds = turn.get("durationMs").and_then(Value::as_u64).unwrap_or_default();
      // An interrupted turn carries no error, so it is named apart, or it would pass for a completed one.
      let interrupted = (status == "interrupted").then_some(Event::Interrupted);
      interrupted.into_iter().chain([Event::Finished { milliseconds, window: None, error, cost: None }]).collect()
    }
    _ => Vec::new(),
  }
}

/// The tool calls an item stands for. A change of several files is one call per file, so that each file is known.
fn calls(item: &Value) -> Vec<(String, &'static str, String)> {
  let id = text(item, "id");
  match text(item, "type").as_str() {
    "commandExecution" => vec![(id, "Bash", text(item, "command").lines().next().unwrap_or_default().chars().take(200).collect())],
    "fileChange" => {
      let changes = list(item, "changes").iter().flat_map(|change| {
        let kind = change.pointer("/kind/type").and_then(Value::as_str).unwrap_or_default();
        let tool = if kind == "add" { "Write" } else { "Edit" };
        let moved = change.pointer("/kind/move_path").and_then(Value::as_str).map(|path| ("Write", path.to_string()));
        std::iter::once((tool, text(change, "path"))).chain(moved)
      });
      changes.enumerate().map(|(at, (tool, path))| (format!("{id}:{at}"), tool, path)).collect()
    }
    "mcpToolCall" => vec![(id, "Tool server", format!("{}: {}", text(item, "server"), text(item, "tool")))],
    "webSearch" => vec![(id, "WebSearch", text(item, "query"))],
    _ => Vec::new(),
  }
}

/// The events of an item that began.
fn tools(item: &Value) -> Vec<Event> {
  calls(item).into_iter().map(|(id, name, summary)| Event::Tool { id, name: name.to_string(), summary }).collect()
}

/// The events of an item that ended.
fn completed(item: &Value) -> Vec<Event> {
  match text(item, "type").as_str() {
    "agentMessage" | "plan" => vec![Event::Reply(text(item, "text"))],
    "reasoning" => {
      let thought = list(item, "summary").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n");
      Some(thought).filter(|thought| !thought.is_empty()).map(Event::Thought).into_iter().collect()
    }
    kind => {
      let failed = matches!(text(item, "status").as_str(), "failed" | "declined");
      let output = match kind {
        "commandExecution" => text(item, "aggregatedOutput"),
        "mcpToolCall" => item.get("error").filter(|error| !error.is_null()).or_else(|| item.get("result")).map(Value::to_string).unwrap_or_default(),
        _ => String::new(),
      };
      calls(item).into_iter().map(|(id, _, _)| Event::Output { id, text: shortened(&output), failed }).collect()
    }
  }
}
