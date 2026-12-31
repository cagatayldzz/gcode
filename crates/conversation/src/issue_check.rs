//! Asking the assistant of a conversation whether the pushed base resolves the issue the conversation was started from. This
//! covers work the app did not deliver itself: a push from a terminal, or an issue that needed no change.

use crate::{named_issues, Conversation, IssueStage, Item, Status};
use serde::{Deserialize, Serialize};

/// The last line of an answer that says the issue is resolved.
const RESOLVED: &str = "Verdict: resolved";

/// What is remembered between the pushes of the base, saved with the conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueCheck {
  /// The commit of the pushed base that was seen or asked about last; another one means something was pushed since.
  pub seen: Option<String>,
  /// The position of the question in the transcript while its answer is awaited.
  pub asked: Option<usize>,
  /// How many messages the user side had sent when the last answer came; the issue is asked about again only after more.
  pub answered: usize,
  /// The commit the issue was found resolved in.
  pub resolved: Option<String>,
}

impl IssueCheck {
  /// Whether there is nothing to save.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }
}

// The steps of one check: noticing a push, asking, and reading the answer.
impl Conversation {
  /// The number of the issue its first message names.
  pub fn named_issue(&self) -> Option<u64> {
    let first = self.items.opening().iter().find_map(|item| match item {
      Item::User { text, .. } => Some(text),
      _ => None,
    })?;
    named_issues(first).next().map(|issue| issue.number)
  }

  /// Whether its issue may still have to be closed, so that the pushed base is worth looking at.
  pub fn follows_base(&self) -> bool {
    !self.archived && !self.discarded && self.issue_check.resolved.is_none() && self.issue_stage != Some(IssueStage::Done) && self.names_issue()
  }

  /// Takes in where the pushed base stands and says whether to ask now. The first look only notes it, so that nothing is asked
  /// because of pushes that happened before anyone was looking.
  pub fn issue_check_due(&mut self, tip: &str) -> bool {
    if !self.follows_base() {
      return false;
    }
    let Some(seen) = &self.issue_check.seen else {
      self.issue_check.seen = Some(tip.to_string());
      return false;
    };
    // Work that still runs, asks or waits to be committed cannot have been pushed as a whole; the push stays noted as new.
    seen != tip
      && self.issue_check.asked.is_none()
      && self.waiting.is_empty()
      && matches!(self.board_status(), Status::Done | Status::Chat)
      && self.said_count() > self.issue_check.answered
  }

  /// Notes that the question about `tip` is the next message.
  pub fn ask_issue_check(&mut self, tip: &str) {
    self.issue_check.seen = Some(tip.to_string());
    self.issue_check.asked = Some(self.items.len());
  }

  /// Reads the answer once its turn is over; `true` when one was read. Anything but a clear yes leaves the issue open.
  pub fn answer_issue_check(&mut self) -> bool {
    let Some(asked) = self.issue_check.asked.filter(|_| !self.working && self.waiting.is_empty()) else { return false };
    self.issue_check.asked = None;
    // The question never became part of the transcript, or was taken back.
    if !matches!(self.items.get(asked), Some(Item::User { .. })) {
      return true;
    }
    // Only the turn of the question counts: a later message of the user begins another one.
    let answer = self.items[asked + 1..].iter().take_while(|item| !matches!(item, Item::User { .. })).filter_map(|item| match item {
      Item::Reply { text, .. } => Some(text),
      _ => None,
    });
    let verdict = answer.last().and_then(|text| text.lines().rev().map(|line| line.trim_matches(['*', '`', '.', ' '])).find(|line| !line.is_empty()));
    if verdict.is_some_and(|line| line.eq_ignore_ascii_case(RESOLVED)) {
      self.issue_check.resolved = self.issue_check.seen.clone();
    }
    self.issue_check.answered = self.said_count();
    true
  }

  /// How many messages were sent to the assistant.
  fn said_count(&self) -> usize {
    self.items.iter().filter(|item| matches!(item, Item::User { .. })).count()
  }
}
