//! Lets one repository read run at a time. Requests that arrive while it runs are folded into a single follow-up, so a burst of
//! changes (a branch switch, a checkout, saving many files) costs one more read instead of one per request.

use std::{
  path::Path,
  time::{Duration, Instant},
};

/// Whether watching the folder `root` reports every change of its repository: the Git folder is inside it, or there is no
/// repository at all, in which case making one is an event too. A project that is a folder of a repository, or a linked
/// worktree, has its Git files elsewhere, where nothing watches.
pub fn events_cover_repository(root: &Path) -> bool {
  root.join(".git").is_dir() || !root.ancestors().any(|folder| folder.join(".git").exists())
}

/// The state of the read in flight and of what is waiting behind it. `T` is what a request wants done once its read is shown.
#[derive(Debug, Default)]
pub struct RefreshGate<T> {
  running: bool,
  /// `Some` when a request arrived during the read; the inner value is the newest payload any of them carried.
  waiting: Option<Option<T>>,
}

impl<T> RefreshGate<T> {
  /// An idle gate.
  pub fn new() -> Self {
    Self { running: false, waiting: None }
  }

  /// A read is asked for. Returns whether it may start now; otherwise it waits for [`RefreshGate::finish`]. Of several waiting
  /// requests the newest payload is kept, but a request without one does not drop an earlier request's payload.
  pub fn request(&mut self, payload: Option<T>) -> bool {
    if !self.running {
      self.running = true;
      return true;
    }
    let kept = self.waiting.take().flatten();
    self.waiting = Some(payload.or(kept));
    false
  }

  /// The read in flight ended. Returns the payload of the follow-up read when requests waited, and keeps the gate busy for it.
  pub fn finish(&mut self) -> Option<Option<T>> {
    self.running = self.waiting.is_some();
    self.waiting.take()
  }

  /// Whether a read is in flight.
  pub fn is_running(&self) -> bool {
    self.running
  }
}

/// How long changes must have stopped before the ones held back are shown.
const SETTLE: Duration = Duration::from_millis(600);

/// How often changes are shown while they do not stop.
const WHILE_BUSY: Duration = Duration::from_secs(2);

/// Spreads out the reads caused by file events. A change after a quiet time is read at once; while a build or a checkout keeps
/// writing, a read happens only every couple of seconds, and once more after the writing stops.
#[derive(Debug, Default)]
pub struct ChangeThrottle {
  /// A change has not been read yet.
  pending: bool,
  last_change: Option<Instant>,
  last_read: Option<Instant>,
}

impl ChangeThrottle {
  /// Looks at the events at `now`: `changed` says whether any arrived since the last look. Returns whether to read now.
  pub fn poll(&mut self, changed: bool, now: Instant) -> bool {
    let since = |time: Option<Instant>| time.map(|time| now.saturating_duration_since(time));
    if changed {
      self.pending = true;
      self.last_change = Some(now);
    }
    let settled = since(self.last_change).is_some_and(|quiet| quiet >= SETTLE);
    let due = since(self.last_read).is_none_or(|waited| waited >= WHILE_BUSY);
    let read = self.pending && (settled || due);
    if read {
      self.pending = false;
      self.last_read = Some(now);
    }
    read
  }
}
