//! When an account is asked for its usage again. One record per account is shared by everything that wants the figures, so that
//! several windows cost one question, a question that fails is repeated ever more rarely, and a program that answered with a model
//! call is not asked again.

use crate::Usage;
use std::time::{Duration, Instant};

/// How old an answer may get while nothing uses up the limit.
pub const USAGE_IDLE_AGE: Duration = Duration::from_secs(300);

/// The same while a conversation is at work.
pub const USAGE_BUSY_AGE: Duration = Duration::from_secs(60);

/// The longest wait after questions that went unanswered.
const LONGEST_WAIT: Duration = Duration::from_secs(3_600);

/// A question that was never closed, as when its window went away, is given up after this long.
const ABANDONED: Duration = Duration::from_secs(60);

/// The state of the questions about one account.
#[derive(Debug, Default)]
pub struct UsageRefresh {
  /// When the question now being asked was started.
  asking: Option<Instant>,
  /// When the last question was started.
  asked: Option<Instant>,
  /// Questions in a row that got no answer.
  failures: u32,
  /// The program answered by calling a model, which spends what the question is about.
  unsupported: bool,
}

// Claiming a question and closing it.
impl UsageRefresh {
  /// Whether the caller is to ask now, for an answer no older than `age`; `forced` is a request of the user, which does not wait
  /// for the answer to age. A caller that is told to ask must call [`UsageRefresh::answered`].
  pub fn claim(&mut self, now: Instant, age: Duration, forced: bool) -> bool {
    let within = |since: Option<Instant>, limit: Duration| since.is_some_and(|since| now.saturating_duration_since(since) < limit);
    if self.unsupported || within(self.asking, ABANDONED) {
      return false;
    }
    let wait = age.saturating_mul(1 << self.failures.min(6)).min(LONGEST_WAIT.max(age));
    if !forced && within(self.asked, wait) {
      return false;
    }
    self.asking = Some(now);
    self.asked = Some(now);
    true
  }

  /// Whether a question is out and has not been answered.
  pub fn is_asking(&self) -> bool {
    self.asking.is_some()
  }

  /// Whether a question has come back at least once, with or without an answer.
  pub fn has_closed(&self) -> bool {
    self.asked.is_some() && (self.asking.is_none() || self.failures > 0)
  }

  /// Closes the question with what came back; `None` when nothing did.
  pub fn answered(&mut self, answer: Option<&Usage>) {
    self.asking = None;
    match answer {
      Some(usage) => {
        self.failures = 0;
        self.unsupported |= usage.unsupported;
      }
      None => self.failures = self.failures.saturating_add(1),
    }
  }
}
