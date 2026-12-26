//! The requests a phone makes. A line is `{"id": 1, "method": "…", …}`; the answer carries the same id with `ok`, `unchanged` or
//! `error`. The first line of a connection must be `hello` with the pairing secret.

use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc::Sender;

/// Raised when a change would break a phone that is not updated.
pub const PROTOCOL_VERSION: u32 = 1;

/// What the user decided about a permission or a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
  Allow,
  /// Allow this tool for the rest of the conversation.
  Always,
  Deny,
}

/// One request of a paired phone.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum Method {
  /// The projects and the conversations.
  Overview,
  /// One conversation with what waits for the user.
  Thread { thread: String },
  /// A message for a conversation.
  Send { thread: String, text: String },
  /// A new conversation in one of the listed projects.
  Start { project: String, text: String },
  /// The decision about a permission request or a plan.
  Answer { thread: String, request: String, decision: Decision },
  /// The answers to the assistant's questions, each as the question and the answer.
  Reply { thread: String, request: String, answers: Vec<(String, String)> },
  /// Ends the running turn.
  Stop { thread: String },
}

/// A request waiting for the application's answer.
pub struct Call {
  pub method: Method,
  /// The answer, or a sentence for the user that says why there is none.
  pub reply: Sender<Result<Value, String>>,
}
