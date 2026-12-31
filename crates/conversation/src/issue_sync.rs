//! Telling the stage an issue should be in apart from the one the hosting service confirmed, and saying when a request that did
//! not get through may be made again. Nothing here talks to a service: the app asks and reports the outcome back.

use crate::{Conversation, IssueStage};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long to wait before each automatic retry of a request that did not get through. After the last one the app stops asking
/// by itself.
pub const ISSUE_RETRY_DELAYS: [Duration; 4] = [Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];

/// What is saved with the conversation about the move of its issue. The stage asked for is `Conversation::issue_stage`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueSync {
  /// The stage asked for still has to reach the service. Conversations saved before this was kept have nothing to send, so that
  /// opening the app moves no old issue.
  pub pending: bool,
  /// The stage the service confirmed last.
  pub acknowledged: Option<IssueStage>,
}

// Keeps conversations without a tracked issue free of the field.
impl IssueSync {
  /// Whether there is nothing to save.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }
}

/// What became of one request to move an issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueOutcome {
  /// The service confirmed the stage.
  Moved,
  /// There is nothing to move: the issue is not one of this repository, or the service has no such stage.
  NotApplicable,
  /// The pull request was closed without being merged, so the issue is not done.
  Unmerged,
  /// No connected account serves the repository.
  NoAccount,
  /// The service refused; asking again is pointless until the account or its permissions change.
  Refused,
  /// The service was not reached or could not answer, with the wait it asked for, if it did.
  Unreached(Option<Duration>),
}

// Noting what the work calls for and what the service confirmed.
impl Conversation {
  /// Asks for the issue to be moved to `stage`. A later call replaces a stage that was not sent yet.
  pub fn want_issue_stage(&mut self, stage: IssueStage) {
    self.issue_stage = Some(stage);
    self.issue_sync.pending = true;
    // Work that goes on again has to reach the base anew before its issue is closed a second time.
    if stage == IssueStage::InProgress {
      self.delivered = None;
      self.issue_check.resolved = None;
    }
  }

  /// The stage still to be sent.
  pub fn pending_issue_stage(&self) -> Option<IssueStage> {
    self.issue_stage.filter(|_| self.issue_sync.pending)
  }

  /// Takes in what became of the request for `sent`. A newer stage asked for meanwhile stays to be sent.
  pub fn answer_issue_stage(&mut self, sent: IssueStage, outcome: IssueOutcome) {
    // The conversation moved to another project while the service was asked.
    if self.issue_stage.is_none() {
      return;
    }
    if outcome == IssueOutcome::Moved {
      self.issue_sync.acknowledged = Some(sent);
    }
    // Only these two settle the matter; every other outcome leaves the stage to be sent later.
    if matches!(outcome, IssueOutcome::Moved | IssueOutcome::NotApplicable) && self.issue_stage == Some(sent) {
      self.issue_sync.pending = false;
    }
  }
}

/// Why no request is made by itself at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
  /// A retry is scheduled.
  Scheduled,
  /// The service asked to be left alone, which counts for any stage.
  Limited,
  /// Every automatic retry was used up; coming back to the app may try once more.
  Exhausted,
  /// Something has to change first, such as the connected account.
  Blocked,
}

/// What to do after a request that did not get through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IssueFollowUp {
  /// Try again after this long; `None` waits for a change.
  pub retry_in: Option<Duration>,
  /// Tell the user. Only the first failure since the last success or retry of the user's is told.
  pub tell: bool,
}

/// The retries of one conversation. It is not saved: a restart tries the pending stage afresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IssueRetry {
  /// The stage of the last failed request.
  stage: Option<IssueStage>,
  failures: usize,
  hold: Option<Hold>,
  told: bool,
}

// The gate in front of each request and what opens it again.
impl IssueRetry {
  /// Whether `stage` may be sent now. A stage other than the failed one is tried at once, unless the service asked for quiet.
  pub fn may_send(&self, stage: IssueStage) -> bool {
    match self.hold {
      None => true,
      Some(Hold::Limited) => false,
      Some(_) => self.stage != Some(stage),
    }
  }

  /// Takes in a request for `stage` that did not get through.
  pub fn failed(&mut self, stage: IssueStage, outcome: IssueOutcome) -> IssueFollowUp {
    // Each stage gets the full run of retries.
    if self.stage != Some(stage) {
      (self.stage, self.failures) = (Some(stage), 0);
    }
    let (retry_in, hold) = match outcome {
      IssueOutcome::Unreached(asked) => match ISSUE_RETRY_DELAYS.get(self.failures) {
        Some(delay) => match asked {
          Some(asked) => (Some(asked.max(*delay)), Hold::Limited),
          None => (Some(*delay), Hold::Scheduled),
        },
        None => (None, Hold::Exhausted),
      },
      _ => (None, Hold::Blocked),
    };
    self.failures += 1;
    self.hold = Some(hold);
    // A pull request closed unmerged is how the work ended, not something that failed.
    let tell = !self.told && outcome != IssueOutcome::Unmerged;
    self.told |= tell;
    IssueFollowUp { retry_in, tell }
  }

  /// The scheduled wait is over.
  pub fn release(&mut self) {
    self.hold = None;
  }

  /// The app was come back to, which may mean the connection is back: one more request once the retries are used up.
  pub fn wake(&mut self) -> bool {
    let woken = self.hold == Some(Hold::Exhausted);
    if woken {
      self.hold = None;
    }
    woken
  }

  /// The account was connected again, or the user asked to retry: everything starts over, except a wait the service asked for.
  pub fn renew(&mut self) {
    if self.hold != Some(Hold::Limited) {
      *self = Self::default();
    }
  }
}
