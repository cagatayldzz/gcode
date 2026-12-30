//! What the computer and the sender say to each other, and the name of an event, which the phone computes too.

use ring::digest;
use serde::{Deserialize, Serialize};

/// Which of Apple's two push services a token belongs to: development builds use the sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
  Sandbox,
  Production,
}

/// What an alert tells, which only picks one of two fixed sentences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
  Waiting,
  Finished,
}

/// Where the sender is to deliver what is sent under a lease.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseRequest {
  /// Apple's delivery token, as hex.
  pub token: String,
  pub environment: Environment,
  /// The phone's own name for its pairing, sent back with every alert so that it ignores those of an earlier one.
  pub tag: String,
  /// The token belongs to a Live Activity instead of the app.
  #[serde(default)]
  pub activity: bool,
  /// Seconds after which the lease lapses unless it is put again.
  pub ttl: u64,
}

/// One thing to deliver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
  /// A notification about one event. `event` is opaque and the same for every sending of it.
  Alert { event: String, kind: Kind, expires: u64 },
  /// The state of a Live Activity: counts only. `at` orders updates, `end` closes the activity.
  Activity { working: u32, waiting: u32, at: u64, end: bool, urgent: bool },
}

/// Why a request to the sender did not succeed, which decides what the computer does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
  /// Apple no longer delivers to this token.
  Gone,
  /// The sender does not know the lease, for example after it restarted.
  Unknown,
  /// The sender will not do this however often it is asked.
  Refused(String),
  /// It may work later.
  Temporary(String),
}

/// The opaque name of an event. The phone computes the same from what it reads, so that a notification it makes itself does not
/// repeat one that arrived by push. `what` is the request's id, or `finished:<time of the conversation>`.
pub fn event_id(tag: &str, thread: &str, what: &str) -> String {
  let digest = digest::digest(&digest::SHA256, format!("{tag}\n{thread}\n{what}").as_bytes());
  digest.as_ref()[..16].iter().map(|byte| format!("{byte:02x}")).collect()
}
