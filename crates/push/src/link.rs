//! The computer's connection to the sender it was told about. Without one configured there is no push and nothing is sent.

use crate::{Failure, Job};
use serde::Deserialize;
use std::{path::Path, time::Duration};

/// The file of the data directory that names the sender: `{"sender": "https://…", "key": "…"}`.
pub const PUSH_CONFIG_FILE: &str = "push.json";

/// How long one request to the sender may take.
const PATIENCE: Duration = Duration::from_secs(15);

/// The sender and the key that lets this computer use it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Config {
  pub sender: String,
  pub key: String,
}

// Reading the file.
impl Config {
  /// The configured sender. Only an encrypted address is taken, or one on this computer for trying things out.
  pub fn load(path: &Path) -> Option<Self> {
    let config: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let local = ["http://127.0.0.1:", "http://localhost:"].iter().any(|start| config.sender.starts_with(start));
    (config.sender.starts_with("https://") || local).then_some(config)
  }
}

/// Makes the requests of a [`crate::Hub`]. It blocks, so it is used off the interface thread.
#[derive(Clone)]
pub struct Link {
  agent: ureq::Agent,
  config: Config,
}

// Asking the sender.
impl Link {
  /// A connection to this sender. Redirects are not followed, so the key goes nowhere else.
  pub fn new(config: Config) -> Self {
    let agent = ureq::Agent::config_builder().timeout_global(Some(PATIENCE)).http_status_as_error(false).max_redirects(0).build().into();
    Self { agent, config }
  }

  /// Does one job.
  pub fn run(&self, job: &Job) -> Result<(), Failure> {
    let base = self.config.sender.trim_end_matches('/');
    let authorization = format!("Bearer {}", self.config.key);
    let sent = match job {
      Job::Put { lease, request } => self.agent.put(format!("{base}/v1/leases/{lease}")).header("Authorization", &authorization).send_json(request),
      Job::Delete { lease } => self.agent.delete(format!("{base}/v1/leases/{lease}")).header("Authorization", &authorization).call(),
      Job::Send { lease, message } => {
        self.agent.post(format!("{base}/v1/leases/{lease}/messages")).header("Authorization", &authorization).send_json(message)
      }
    };
    let status = sent.map_err(|error| Failure::Temporary(error.to_string()))?.status().as_u16();
    match status {
      200..=299 => Ok(()),
      404 => Err(Failure::Unknown),
      410 => Err(Failure::Gone),
      429 | 500..=599 => Err(Failure::Temporary(format!("The push sender answered {status}."))),
      _ => Err(Failure::Refused(format!("The push sender refused the request ({status})."))),
    }
  }
}
