//! The requests a phone makes. A line is `{"id": 1, "method": "…", …}`; the answer carries the same id with `ok`, `unchanged` or
//! `error`. The first line of a connection must be `hello` with the pairing secret and the phone's protocol version; its answer names the
//! computer's version and capabilities.
//! After `watch` the connection only carries the computer's lines: the conversation, then each `change` to it, and a `ping` while
//! there is none.

use crate::Signal;
use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc::Sender;

/// Raised when a change would break a phone that is not updated.
pub const PROTOCOL_VERSION: u32 = 1;

/// The oldest phone that is still served. A phone that names no version speaks version 1.
pub const OLDEST_PHONE_VERSION: u32 = 1;

/// The methods this computer answers, told to the phone so that it offers only those. A computer that lists none answers the ones
/// of version 1, so a new method has to be added here to be offered.
pub const CAPABILITIES: &[&str] =
  &["overview", "thread", "watch", "send", "start", "input", "answer", "reply", "stop", "folder", "file", "git", "terminals", "screen"];

/// Whose folder a look at files or the repository means: a listed project's, or the one a conversation works in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Place {
  #[serde(default)]
  pub project: Option<String>,
  #[serde(default)]
  pub thread: Option<String>,
}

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
  /// The same, followed by what changes in it until the phone closes the connection.
  Watch { thread: String },
  /// A message for a conversation.
  Send { thread: String, text: String },
  /// A new conversation in one of the listed projects.
  Start { project: String, text: String },
  /// The whole input of a waiting request, for one that was sent cut off.
  Input { thread: String, request: String },
  /// The decision about a permission request or a plan. Agreeing names the revision of the request that was reviewed.
  Answer {
    thread: String,
    request: String,
    decision: Decision,
    #[serde(default)]
    revision: Option<String>,
  },
  /// The answers to the assistant's questions, each as the question and the answer.
  Reply { thread: String, request: String, answers: Vec<(String, String)> },
  /// Ends the running turn.
  Stop { thread: String },
  /// The entries of a folder; `path` is relative to the place, empty for the place itself.
  Folder {
    #[serde(flatten)]
    place: Place,
    path: String,
  },
  /// The text of a file, relative to the place.
  File {
    #[serde(flatten)]
    place: Place,
    path: String,
  },
  /// The branch and the changed files of the place's repository.
  Git {
    #[serde(flatten)]
    place: Place,
  },
  /// The terminals of a listed project; an empty one means those of the home folder.
  Terminals { project: String },
  /// What one of those terminals shows.
  Screen { project: String, terminal: String },
}

/// A request waiting for the application's answer.
pub struct Call {
  pub method: Method,
  /// The answer, or a sentence for the user that says why there is none.
  pub reply: Sender<Result<Value, String>>,
  /// With `Watch` only: what the application raises when the conversation changes.
  pub changes: Option<Signal>,
}
