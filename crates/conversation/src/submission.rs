//! The message that was handed to the assistant and whose turn has not ended. It is saved with the conversation, so that a
//! message nobody confirmed is never taken for delivered or sent again without the user asking, also after a restart.

use crate::transcript::new_id;
use serde::{Deserialize, Serialize};

/// How far a message got. A turn that ended has no submission any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubmissionState {
  /// It waits for the files to be saved or for the assistant; nothing was written to it.
  Pending,
  /// It was written to the assistant, which has not shown that it has it.
  Dispatched,
  /// The assistant answered it or began its turn.
  Accepted,
  /// The turn ended without the assistant ever confirming it, so it may or may not have it.
  Uncertain,
}

/// One message on its way to the assistant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Submission {
  /// The name the app gave it, which a program that can is asked to keep with the turn.
  pub id: String,
  /// The words of the user, to be sent again if they ask for it.
  pub text: String,
  pub state: SubmissionState,
  /// The program's name for the turn, once it gave one.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub turn: Option<String>,
}

// Making one.
impl Submission {
  /// A message that has not left yet, under a new name.
  pub fn new(text: &str) -> Self {
    Self { id: new_id(), text: text.to_string(), state: SubmissionState::Pending, turn: None }
  }
}
