//! What a phone is shown of a waiting request and when it may agree to it. A long input is sent cut off, so agreeing needs the
//! revision of the request as it is now, which the phone only offers once it holds the whole input.

use crate::{identity::hex, Decision};
use ring::digest;
use serde_json::Value;

/// The most characters of a request's input sent with every look at a conversation.
pub const PREVIEW_LIMIT: usize = 1_500;

/// The most characters of an input a phone can be asked to read; a longer one is agreed to at the computer only.
pub const REVIEW_LIMIT: usize = 100_000;

/// A short name for a content, which changes whenever the content does.
pub(crate) fn fingerprint(content: &str) -> String {
  hex(&digest::digest(&digest::SHA256, content.as_bytes()).as_ref()[..12])
}

/// Why a phone may not agree to a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
  /// The phone did not name the request as it is now.
  Stale,
  /// The input is longer than a phone can be asked to read.
  TooLarge,
}

/// A waiting request as a phone reviews it.
#[derive(Clone, Debug)]
pub struct Review {
  input: String,
  revision: String,
  /// Whether what is agreed to reaches the phone by other means, as the text of a plan does.
  sent_whole: bool,
}

// Building one and judging an answer to it.
impl Review {
  /// The review of a request. `sent_whole` says that the phone already gets all of what is agreed to.
  pub fn new(id: &str, tool: &str, input: &Value, suggestions: &Value, sent_whole: bool) -> Self {
    // Keys are sorted here because `serde_json/preserve_order`, which another crate of the same build may turn on, would
    // otherwise change the text and the revision of the same request.
    let mut content = serde_json::json!([id, tool, input, suggestions]);
    content.sort_all_objects();
    // Everything an approval acts on counts, so that a request replaced under the same id has another revision.
    let revision = fingerprint(&content.to_string());
    Self { input: serde_json::to_string_pretty(&content[2]).unwrap_or_default(), revision, sent_whole }
  }

  /// The start of the input, marked when there is more.
  pub fn preview(&self) -> String {
    match self.input.char_indices().nth(PREVIEW_LIMIT) {
      Some((end, _)) => format!("{}…", &self.input[..end]),
      None => self.input.clone(),
    }
  }

  /// Whether what a look at the conversation carries is all there is to review.
  pub fn complete(&self) -> bool {
    self.sent_whole || self.input.chars().nth(PREVIEW_LIMIT).is_none()
  }

  /// Whether it can only be agreed to at the computer.
  pub fn desktop_only(&self) -> bool {
    !self.sent_whole && self.input.chars().nth(REVIEW_LIMIT).is_some()
  }

  /// The name of the request as it is now.
  pub fn revision(&self) -> &str {
    &self.revision
  }

  /// The whole input, unless it is too long for a phone.
  pub fn input(&self) -> Result<&str, Refusal> {
    if self.desktop_only() {
      Err(Refusal::TooLarge)
    } else {
      Ok(&self.input)
    }
  }

  /// Whether a decision is accepted. Refusing is always possible; agreeing needs the current revision.
  pub fn permits(&self, decision: Decision, revision: Option<&str>) -> Result<(), Refusal> {
    if decision == Decision::Deny {
      Ok(())
    } else if self.desktop_only() {
      Err(Refusal::TooLarge)
    } else if revision == Some(self.revision.as_str()) {
      Ok(())
    } else {
      Err(Refusal::Stale)
    }
  }
}
