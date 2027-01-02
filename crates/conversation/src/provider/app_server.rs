//! The adapter of the assistant that is talked to through an app server; `app_server_protocol.rs` reads and writes its lines.

use super::{account_folder, app_server_protocol::SERVERS_OPTION, usable_only, AppServerProtocol, Found, Logs, Opening, Protocol, Provider};
use crate::{history::codex_line, read_codex, Observation, Reply, Usage};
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
      // The answer comes as one event per line, which also says what the request used.
      "--json",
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

  fn reply(&self, output: &str) -> Reply {
    let events: Vec<Value> = output.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let kind = |event: &Value| event.get("type").and_then(Value::as_str).map(str::to_owned);
    if !events.iter().any(|event| kind(event).is_some_and(|kind| kind == "thread.started" || kind.starts_with("turn."))) {
      return Reply::plain(output);
    }
    let mut reply = Reply::default();
    for event in &events {
      let text = |path: &str| event.pointer(path).and_then(Value::as_str).map(str::to_owned);
      match kind(event).as_deref() {
        Some("thread.started") => reply.request = text("/thread_id"),
        Some("item.completed") if text("/item/type").as_deref() == Some("agent_message") => reply.text = text("/item/text").unwrap_or_default(),
        Some("turn.failed" | "error") => {
          reply.failed = true;
          reply.text = text("/error/message").or_else(|| text("/message")).unwrap_or_default();
        }
        Some("turn.completed") => {
          let Some(usage) = event.get("usage") else { continue };
          let [input, cached, written, output, thinking] =
            ["input_tokens", "cached_input_tokens", "cache_write_input_tokens", "output_tokens", "reasoning_output_tokens"]
              .map(|name| usage.get(name).and_then(Value::as_u64));
          // What was cached is counted inside the input. The events do not name the model.
          let (cached, written) = (cached.unwrap_or(0), written.unwrap_or(0));
          reply.used.push(Observation {
            input: input.unwrap_or(0).saturating_sub(cached + written),
            cache_read: cached,
            cache_write: written,
            output: output.unwrap_or(0),
            thinking: thinking.unwrap_or(0),
            incomplete: input.is_none() || output.is_none(),
            ..Observation::default()
          });
        }
        _ => {}
      }
    }
    reply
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
    said(identity(sign_in)?.get("name"))
  }

  fn email_and_plan(&self, sign_in: &Value) -> (Option<String>, Option<String>) {
    let Some(claims) = identity(sign_in) else { return (None, None) };
    // The plan is among the claims the service adds under its own name.
    let plan = claims.get("https://api.openai.com/auth").and_then(|auth| auth.get("chatgpt_plan_type"));
    (said(claims.get("email")), said(plan))
  }
}

/// What the identity token of a sign-in says about the person. It is only shown, never trusted, so the signature is not checked.
fn identity(sign_in: &Value) -> Option<Value> {
  // The claims are the middle part of the token.
  let claims = sign_in.get("tokens")?.get("id_token")?.as_str()?.split('.').nth(1)?;
  serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?).ok()
}

/// A claim as text, when it holds any.
fn said(claim: Option<&Value>) -> Option<String> {
  claim?.as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned)
}
