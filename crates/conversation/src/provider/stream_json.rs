//! The adapter of the assistant that streams JSON lines on its pipes for a conversation and answers `/usage` for the limits.

use super::{account_folder, usable_only, Found, Logs, Opening, Protocol, Provider};
use crate::{
  allow_always_line, allow_line, answers_line, deny_line, history::claude_line, initialize_line, interrupt_line, is_heartbeat, parse, proceed_line,
  read_claude, reread_line, user_line, Event, Request, Usage, CLAUDE_ARGUMENTS,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
  ffi::OsString,
  path::{Path, PathBuf},
  process::Command,
};

/// The request that makes it list its models, without sending anything to a model.
const MODELS_REQUEST: &str = "{\"type\":\"control_request\",\"request_id\":\"models\",\"request\":{\"subtype\":\"initialize\"}}\n";

/// What it says when it is asked to resume a session it no longer keeps.
const SESSION_LOST: &str = "No conversation found with session ID";

/// The assistant.
pub(super) struct StreamJson;

/// Its JSON line protocol, which `protocol.rs` reads and writes.
#[derive(Debug)]
pub struct StreamJsonProtocol;

// Each line is built and read by `protocol.rs`.
impl Protocol for StreamJsonProtocol {
  fn parse(&self, line: &str) -> Vec<Event> {
    parse(line)
  }

  fn is_heartbeat(&self, line: &str) -> bool {
    is_heartbeat(line)
  }

  fn initialize_line(&self) -> String {
    initialize_line()
  }

  fn user_line(&self, message: &str) -> String {
    user_line(message)
  }

  fn interrupt_line(&self, number: u64) -> String {
    interrupt_line(number)
  }

  fn allow_line(&self, request: &Request) -> String {
    allow_line(request)
  }

  fn allow_always_line(&self, request: &Request) -> String {
    allow_always_line(request)
  }

  fn answers_line(&self, request: &Request, answers: &[(String, String)]) -> String {
    answers_line(request, answers)
  }

  fn deny_line(&self, request: &Request) -> String {
    deny_line(request)
  }

  fn proceed_line(&self, id: &str) -> String {
    proceed_line(id)
  }

  fn reread_line(&self, id: &str, file: &Path) -> String {
    reread_line(id, file)
  }

  fn session_lost(&self, error: &str) -> bool {
    error.contains(SESSION_LOST)
  }
}

// What else the app asks of it.
impl Provider for StreamJson {
  fn id(&self) -> &'static str {
    "claude"
  }

  fn protocol(&self) -> Option<&'static dyn Protocol> {
    Some(&StreamJsonProtocol)
  }

  fn models_request(&self) -> Option<&'static str> {
    Some(MODELS_REQUEST)
  }

  fn models(&self, output: &str) -> Vec<Found> {
    /// One entry of the response.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Model {
      value: String,
      display_name: String,
      #[serde(default)]
      overflow: bool,
      #[serde(default)]
      supported_effort_levels: Vec<String>,
    }
    // The answer is one line among whatever else it writes.
    let listed = output.lines().find_map(|line| {
      let value: Value = serde_json::from_str(line).ok()?;
      let models = value.pointer("/response/response/models")?.clone();
      serde_json::from_value::<Vec<Model>>(models).ok()
    });
    usable_only(
      listed
        .unwrap_or_default()
        .into_iter()
        // Its own "default" is the card's "Default" row.
        .filter(|model| model.value != "default")
        .map(|model| Found { name: model.value, title: model.display_name, efforts: model.supported_effort_levels, more: model.overflow })
        .collect(),
    )
  }

  fn effort_arguments(&self, level: &str) -> Vec<String> {
    vec!["--effort".into(), level.into()]
  }

  fn usage_arguments(&self) -> Vec<String> {
    CLAUDE_ARGUMENTS.map(str::to_owned).to_vec()
  }

  fn read_usage(&self, command: Command) -> Option<Usage> {
    read_claude(command)
  }

  fn logs(&self) -> Option<Logs> {
    Some(Logs { variable: "CLAUDE_CONFIG_DIR", home: ".claude", folders: &["projects"], read: claude_line })
  }

  fn question_arguments(&self, question: &str, system: &str) -> Option<Vec<String>> {
    // The small model answers quickly and costs little. The question stands right after `-p`: `--tools` takes every word that
    // follows it. No tool servers either; the settings stay, since a sign-in may depend on them (a proxy or an API key helper).
    let words = ["-p", question, "--model", "haiku", "--no-session-persistence", "--system-prompt", system, "--strict-mcp-config", "--tools", ""];
    Some(words.map(str::to_owned).to_vec())
  }

  fn default_writing_model(&self) -> Option<&'static str> {
    // A small model: a message is short and the user is waiting for it.
    Some("haiku")
  }

  fn writing_arguments(&self, system: &str, model: Option<&str>) -> Option<Vec<String>> {
    // The same limits as a question; the request comes on the input, since a diff is too long for an argument.
    let model = model.or(self.default_writing_model())?;
    let words = ["-p", "--model", model, "--no-session-persistence", "--system-prompt", system, "--strict-mcp-config", "--tools", ""];
    Some(words.map(str::to_owned).to_vec())
  }

  fn reads_project_servers(&self) -> bool {
    true
  }

  // Its terminal resumes a session by an option.
  fn terminal_arguments(&self, session: &str, options: Vec<String>, _: &Opening) -> Option<Vec<String>> {
    // The interactive program takes the same options as the one that talks in JSON lines.
    super::usable_session(session).then(|| ["--resume".to_string(), session.to_string()].into_iter().chain(options).collect())
  }

  fn tool_server_arguments(&self, blocked: &[String], added: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut arguments = Vec::new();
    // Without a question to ask, the program would start every server of the project; a rejected one stays off in every mode.
    if !blocked.is_empty() {
      arguments.extend(["--settings".to_string(), serde_json::json!({ "disabledMcpjsonServers": blocked }).to_string()]);
    }
    if !added.is_empty() {
      arguments.extend(["--mcp-config".to_string(), serde_json::json!({ "mcpServers": added }).to_string()]);
    }
    arguments
  }

  fn sign_in_file(&self, folder: Option<PathBuf>, variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    // Without a folder of its own, this file is kept in the home folder itself.
    Some(account_folder(folder, variable, "CLAUDE_CONFIG_DIR", "")?.join(".claude.json"))
  }

  fn person_name(&self, sign_in: &Value) -> Option<String> {
    let account = sign_in.get("oauthAccount")?;
    // An older sign-in has only the name the person is called by.
    ["fullName", "displayName"].iter().find_map(|field| account.get(field)?.as_str().filter(|name| !name.trim().is_empty())).map(str::to_owned)
  }
}
