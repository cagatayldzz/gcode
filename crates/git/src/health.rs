//! Repository health: a few read-only checks of the things that commonly go wrong, each said in a sentence.

use crate::commit_actions::git;
use git2::Repository;
use std::path::Path;

/// Loose objects beyond this size, in KiB, are worth packing.
const LOOSE_KIB: u64 = 100 * 1024;

/// One check's result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
  pub healthy: bool,
  pub text: String,
}

/// Runs the checks: object integrity (`git fsck`), an unfinished operation, a detached HEAD, a missing identity, and the size
/// of unpacked objects. Nothing is repaired or changed.
pub fn repository_health(path: &Path) -> Result<Vec<Finding>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path).map_err(message)?;
  let mut findings = Vec::new();
  let mut add = |healthy: bool, text: String| findings.push(Finding { healthy, text });

  let fsck = git(path, &["fsck", "--connectivity-only", "--no-dangling", "--no-progress"])?;
  if fsck.status.success() {
    add(true, "All objects the history needs are there.".into());
  } else {
    let detail =
      String::from_utf8_lossy(&fsck.stderr).lines().chain(String::from_utf8_lossy(&fsck.stdout).lines()).take(3).collect::<Vec<_>>().join(" ");
    add(false, format!("The object database has problems: {detail}"));
  }
  let operation = crate::Operation::read(&repository);
  if operation == crate::Operation::Idle {
    add(true, "No Git operation is unfinished.".into());
  } else {
    add(false, format!("{} is unfinished. Finish or abort it.", operation.label()));
  }
  if repository.head_detached().unwrap_or(false) {
    add(false, "HEAD is detached: new commits belong to no branch.".into());
  }
  let config = repository.config().map_err(message)?.snapshot().map_err(message)?;
  if config.get_str("user.name").is_err() || config.get_str("user.email").is_err() {
    add(false, "No name or e-mail is set for commits (user.name, user.email).".into());
  }
  let counted = String::from_utf8_lossy(&git(path, &["count-objects", "-v"])?.stdout).into_owned();
  let loose = counted.lines().find_map(|line| line.strip_prefix("size: ")?.trim().parse::<u64>().ok()).unwrap_or(0);
  if loose > LOOSE_KIB {
    add(false, format!("{} MB of objects are not packed. `git gc` packs them.", loose / 1024));
  }
  Ok(findings)
}
