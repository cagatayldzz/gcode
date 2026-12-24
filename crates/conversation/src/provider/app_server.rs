//! The adapter of the assistant that is asked through an app server. It has no conversation view yet, so its sessions run in a
//! terminal.

use super::{account_folder, usable_only, Found, Provider};
use crate::{read_codex, Agent, Usage};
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

  fn log_agent(&self) -> Agent {
    Agent::Codex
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
