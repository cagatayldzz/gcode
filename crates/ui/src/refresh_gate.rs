//! Lets one repository read run at a time. Requests that arrive while it runs are folded into a single follow-up, so a burst of
//! changes (a branch switch, a checkout, saving many files) costs one more read instead of one per request.

use std::{
  path::{Path, PathBuf},
  time::{Duration, Instant},
};

/// What has to be watched beside the project's own folder so that file events report every change of what the window shows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WatchPlan {
  /// Working trees and added folders outside the watched project folder.
  pub folders: Vec<PathBuf>,
  /// Git folders that lie outside their working tree, as (the shared folder, the working tree's own).
  pub git_folders: Vec<(PathBuf, PathBuf)>,
}

/// The [`WatchPlan`] of a window with the project `root` and the `added` folders. A project that is a folder of a repository needs
/// the whole working tree, and a linked worktree needs the Git folder of its repository. `None` when that is not worth watching
/// (a repository that takes in the whole of `home`), so that the timer keeps reading.
pub fn watch_plan(root: &Path, added: &[PathBuf], home: Option<&Path>) -> Option<WatchPlan> {
  let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
  let home = home.map(real);
  let watched = real(root);
  let mut plan = WatchPlan::default();
  for folder in std::iter::once(root).chain(added.iter().map(PathBuf::as_path)) {
    let folder = real(folder);
    let places = ws_git::repository_places(&folder);
    let tree = places.as_ref().map_or_else(|| folder.clone(), |places| places.workdir.clone());
    if tree != folder && home.as_deref().is_some_and(|home| home.starts_with(&tree)) {
      return None;
    }
    // An added folder inside the repository is covered by its working tree.
    if tree != watched && !plan.folders.contains(&tree) {
      plan.folders.push(tree.clone());
    }
    if let Some(places) = places.filter(|places| !places.common_dir.starts_with(&tree)) {
      let pair = (places.common_dir, places.git_dir);
      if !plan.git_folders.contains(&pair) {
        plan.git_folders.push(pair);
      }
    }
  }
  Some(plan)
}

/// How old the last full read may get while file events report every change. They leave a few things out (a tracked file that an
/// ignore rule also matches, the user's global ignore rules, a lost event), which the timer therefore still finds, only later.
pub const FALLBACK_AGE: Duration = Duration::from_secs(120);

/// The same limit for coming back to the window, which is when someone looks for what another program just did.
pub const RETURN_AGE: Duration = Duration::from_secs(30);

/// Whether a routine refresh has to walk the working tree again. Without events reporting every change it always has to; with
/// them only once the last walk (`age`, `None` for never) is older than `trusted_for`.
pub fn full_read_due(watched: bool, age: Option<Duration>, trusted_for: Duration) -> bool {
  !watched || age.is_none_or(|age| age >= trusted_for)
}

/// How long to leave another project's badge alone after reading it took `cost`, so that a repository that is slow to walk is not
/// walked round after round. `None` when the next round may read it again, `every` being the time between two rounds.
pub fn badge_hold(cost: Duration, every: Duration) -> Option<Duration> {
  /// The part of the time one badge may keep a core busy: a twentieth.
  const SHARE: u32 = 20;
  /// A badge is never left older than this.
  const LONGEST: Duration = Duration::from_secs(120);
  let hold = cost.saturating_mul(SHARE).min(LONGEST);
  (hold > every).then_some(hold)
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
