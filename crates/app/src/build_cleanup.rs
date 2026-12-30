//! A development build removes the old build output of its own source tree while it runs. Removing it takes about a minute, which
//! would otherwise hold up every build. A release build does nothing here.

use std::{
  path::Path,
  process::{Child, Command, Stdio},
  time::{Duration, SystemTime},
};

/// How long to wait before checking the build cache again on development launches.
const INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Starts the cleanup of the source tree at `root` at low priority, unless one started within the last hour or the tree has no
/// script or build output.
pub fn prune_when_due(root: &Path) -> Option<Child> {
  let (script, target) = (root.join("scripts/build/prune-target.sh"), root.join("target"));
  if !script.is_file() || !target.is_dir() {
    return None;
  }
  let stamp = target.join(".last-prune");
  // A stamp from the future (a changed clock) does not put the cleanup off.
  let recent = |time: SystemTime| time.elapsed().is_ok_and(|age| age < INTERVAL);
  if std::fs::metadata(&stamp).and_then(|metadata| metadata.modified()).is_ok_and(recent) {
    return None;
  }
  // The stamp is written before the start, so a restart during the cleanup does not begin a second one.
  if let Err(error) = std::fs::write(&stamp, "") {
    ws_activity::error("cleanup", || format!("Could not record the build cleanup: {error}"));
    return None;
  }
  let child = Command::new("nice").arg("bash").arg(script).arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
  child.inspect_err(|error| ws_activity::error("cleanup", || format!("Could not start the build cleanup: {error}"))).ok()
}
