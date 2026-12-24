//! How far the checked-out base is behind `origin`; `base.rs` moves it forward.

use super::*;

/// How far the checked-out branch is behind `origin`, as last fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehindBase {
  /// The checked-out branch.
  pub base: String,
  /// The commits `origin` has that it lacks.
  pub commits: usize,
}

/// Whether the branch the folder shows is behind the one of the same name on `origin`. Only what was fetched is read, so this
/// never waits for the network.
pub fn behind_origin(path: &Path) -> Option<BehindBase> {
  let base = crate::checked_out_branch(path)?;
  let repository = Repository::discover(path).ok()?;
  let head = repository.head().ok()?.peel_to_commit().ok()?.id();
  let (_, commits) = repository.graph_ahead_behind(head, remote_tip(&repository, &base)?).ok()?;
  (commits > 0).then_some(BehindBase { base, commits })
}
