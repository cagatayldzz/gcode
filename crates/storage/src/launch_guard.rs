//! Launch guard: a way back into an app that crashes while it starts. A marker file is written when a launch begins and removed once
//! the first window has been up for a moment. A marker that is still there at the next launch means the previous one never finished
//! (a crash, a hang, a force quit), so that launch starts in safe mode: no project is restored and the window uses the default size.

use crate::data_dir;
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    OnceLock,
  },
};

/// The marker file in the data directory; it holds how many launches in a row have started without finishing.
const MARKER: &str = "launching";

/// Development builds share profile data with releases but track their own startup.
const DEVELOPMENT_MARKER: &str = "launching-dev";

/// How a launch starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchOutcome {
  /// Whether this launch starts in safe mode.
  pub safe: bool,
  /// How many launches before this one started and never finished.
  pub failures: u32,
  /// Whether safe mode was asked for (the `--safe-mode` argument or the environment variable) rather than found out.
  pub forced: bool,
}

/// The safe start that the first window has yet to take; later windows of the same run open normally.
static PENDING: AtomicBool = AtomicBool::new(false);

/// The failure count that belongs to the pending safe start.
static PENDING_FAILURES: AtomicU32 = AtomicU32::new(0);

/// Whether the pending safe start was asked for.
static PENDING_FORCED: AtomicBool = AtomicBool::new(false);

/// The outcome of this process's launch, so that beginning twice does not count as a second launch.
static BEGUN: OnceLock<LaunchOutcome> = OnceLock::new();

/// The marker file of a data directory.
fn marker_path(dir: &Path) -> PathBuf {
  // The debug and installed applications can both be running under different bundle identifiers.
  dir.join(if cfg!(debug_assertions) { DEVELOPMENT_MARKER } else { MARKER })
}

/// The marker file of this build in the data directory. The installer of an update watches it: it appears when the new version
/// starts and is removed once its window has stayed up, which is how a version that does not start is told from one that does.
pub fn launch_marker() -> PathBuf {
  marker_path(&data_dir())
}

/// Decides how the launch starts and leaves the marker behind. Writing is best effort: a folder that cannot be written costs the
/// guard, never the launch.
pub fn begin_launch_in(dir: &Path, forced: bool) -> LaunchOutcome {
  let previous = fs::read_to_string(marker_path(dir)).map_or(0, |text| text.trim().parse::<u32>().unwrap_or(1));
  let outcome = LaunchOutcome { safe: forced || previous > 0, failures: previous, forced };
  if fs::create_dir_all(dir).is_ok() {
    let _ = fs::write(marker_path(dir), (previous + 1).to_string());
  }
  outcome
}

/// Marks the launch as finished, so the next one starts normally.
pub fn finish_launch_in(dir: &Path) {
  let _ = fs::remove_file(marker_path(dir));
}

/// Begins the launch of this process: safe mode is asked for with the `--safe-mode` argument or the `SAFE_MODE` environment variable
/// of the product, and is chosen on its own after a launch that did not finish. Call it once, first thing at startup.
pub fn begin_launch() -> LaunchOutcome {
  *BEGUN.get_or_init(|| {
    let forced = std::env::args().any(|argument| argument == "--safe-mode") || ws_product::env_var("SAFE_MODE").is_some_and(|value| value != "0");
    let outcome = begin_launch_in(&data_dir(), forced);
    if outcome.safe {
      PENDING_FAILURES.store(outcome.failures, Ordering::SeqCst);
      PENDING_FORCED.store(outcome.forced, Ordering::SeqCst);
      PENDING.store(true, Ordering::SeqCst);
    }
    outcome
  })
}

/// Marks this launch as finished. Call it once a window has been up for a moment, and when the app quits.
pub fn finish_launch() {
  finish_launch_in(&data_dir());
}

/// Whether a safe start is waiting for its window; it does not take the start.
pub fn safe_start_pending() -> bool {
  PENDING.load(Ordering::SeqCst)
}

/// Takes the safe start: the first window that asks gets it, and later windows get `None`.
pub fn take_safe_start() -> Option<LaunchOutcome> {
  PENDING.swap(false, Ordering::SeqCst).then(|| LaunchOutcome {
    safe: true,
    failures: PENDING_FAILURES.load(Ordering::SeqCst),
    forced: PENDING_FORCED.load(Ordering::SeqCst),
  })
}
