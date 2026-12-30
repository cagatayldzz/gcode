//! The adapter of the assistant that is talked to through an app server; `app_server_protocol.rs` reads and writes its lines.

use super::{account_folder, app_server_protocol::SERVERS_OPTION, usable_only, AppServerProtocol, Found, Logs, Opening, Protocol, Provider};
use crate::{history::codex_line, read_codex, Usage};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::Deserialize;
use serde_json::Value;
use std::{ffi::OsString, path::PathBuf, process::Command};

/// The assistant.
pub(super) struct AppServer;

// What the app asks of it.
impl Provider for AppServer {
  fn id(&self) -> &'static str {
    "codex"
  }

  fn protocol(&self) -> Option<&'static dyn Protocol> {
    Some(&AppServerProtocol)
  }

  fn models(&self, output: &str) -> Vec<Found> {
    /// The whole document.
    #[derive(Deserialize)]
    struct Document {
      models: Vec<Model>,
    }
    /// One entry of it.
    #[derive(Deserialize)]
    struct Model {
      slug: String,
      display_name: String,
      #[serde(default)]
      visibility: String,
      #[serde(default)]
      supported_reasoning_levels: Vec<Level>,
    }
    /// One reasoning level of a model.
    #[derive(Deserialize)]
    struct Level {
      effort: String,
    }
    let Ok(document) = serde_json::from_str::<Document>(output) else { return Vec::new() };
    // Only what its own picker lists, in its order.
    let listed = document.models.into_iter().filter(|model| model.visibility == "list").map(|model| Found {
      name: model.slug,
      title: model.display_name,
      efforts: model.supported_reasoning_levels.into_iter().map(|level| level.effort).collect(),
      more: false,
    });
    usable_only(listed.collect())
  }

  fn effort_arguments(&self, level: &str) -> Vec<String> {
    vec!["-c".into(), format!("model_reasoning_effort={level}")]
  }

  fn usage_arguments(&self) -> Vec<String> {
    vec!["app-server".to_owned()]
  }

  fn read_usage(&self, command: Command) -> Option<Usage> {
    read_codex(command)
  }

  fn logs(&self) -> Option<Logs> {
    Some(Logs { variable: "CODEX_HOME", home: ".codex", folders: &["sessions", "archived_sessions"], read: codex_line })
  }

  fn writing_arguments(&self, _system: &str, model: Option<&str>) -> Option<Vec<String>> {
    // No saved session, no shell and nothing writable. The user's settings are left out so that no tool server or hook of
    // theirs starts; the sign-in is kept apart from them and still applies. `-` reads the request from the input.
    let words = [
      "exec",
      "--ephemeral",
      "--skip-git-repo-check",
      "--ignore-user-config",
      "--sandbox",
      "read-only",
      "--disable",
      "shell_tool",
      "--color",
      "never",
    ];
    let mut words = words.map(str::to_owned).to_vec();
    // The settings are left out, so without this option the program's built-in default writes.
    if let Some(model) = model {
      words.extend(["--model".to_owned(), model.to_owned()]);
    }
    words.push("-".to_owned());
    Some(words)
  }

  fn writing_input(&self, system: &str, request: &str) -> String {
    // There is no option for the rules, so they stand in front of the request.
    format!("{system}\n\n{request}")
  }

  // Its terminal resumes by a subcommand and takes some of a conversation's options as settings.
  fn terminal_arguments(&self, session: &str, options: Vec<String>, opening: &Opening) -> Option<Vec<String>> {
    super::usable_session(session).then(|| {
      ["resume".to_string(), session.to_string()].into_iter().chain(super::app_server_protocol::terminal_options(options, opening)).collect()
    })
  }

  // It does not read the project's file of tool servers, so there is nothing to block: the allowed ones are all it gets.
  fn tool_server_arguments(&self, _: &[String], added: &serde_json::Map<String, Value>) -> Vec<String> {
    if added.is_empty() {
      return Vec::new();
    }
    let mut servers = added.clone();
    // The shared file format says `type` and `headers`; this program tells the kind from the fields and names the headers apart.
    for server in servers.values_mut().filter_map(Value::as_object_mut) {
      server.remove("type");
      if let Some(headers) = server.remove("headers") {
        server.insert("http_headers".into(), headers);
      }
    }
    vec![SERVERS_OPTION.to_string(), Value::Object(servers).to_string()]
  }

  fn sign_in_file(&self, folder: Option<PathBuf>, variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    Some(account_folder(folder, variable, "CODEX_HOME", ".codex")?.join("auth.json"))
  }

  fn person_name(&self, sign_in: &Value) -> Option<String> {
    // The name is in the middle part of the identity token. It is only shown, never trusted, so the signature is not checked.
    let claims = sign_in.get("tokens")?.get("id_token")?.as_str()?.split('.').nth(1)?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?).ok()?;
    claims.get("name")?.as_str().filter(|name| !name.trim().is_empty()).map(str::to_owned)
  }
}
