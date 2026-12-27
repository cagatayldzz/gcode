//! Timing marks of one launch, for the startup benchmark (`ws-app`, `startup-bench`). They are written only when
//! `<prefix>_STARTUP_TRACE` names a file; otherwise every call costs one check.

use std::{
  collections::HashSet,
  fs::{File, OpenOptions},
  io::Write as _,
  path::Path,
  sync::{Mutex, OnceLock},
  time::{SystemTime, UNIX_EPOCH},
};

/// The background reads a launch waits for before the window counts as ready. Each is also a mark of its own, so a slow one shows.
pub const BACKGROUND: [&str; 5] = ["chats", "drafts", "recovery", "repository", "index"];

/// The mark made once every part of [`BACKGROUND`] has been made.
pub const BACKGROUND_READY: &str = "background_ready";

/// The mark of the first keystroke the focused window took.
pub const INPUT_ACCEPTED: &str = "input_accepted";

/// The marks of one launch: each name is written the first time only, so that later windows and refreshes do not move it.
pub struct Trace {
  file: File,
  made: HashSet<&'static str>,
}

// Writing marks and telling when the launch is over.
impl Trace {
  /// A trace that appends to the file at `path`.
  pub fn open(path: &Path) -> std::io::Result<Self> {
    Ok(Self { file: OpenOptions::new().create(true).append(true).open(path)?, made: HashSet::new() })
  }

  /// Writes `name` with the time `micros` since the epoch, then the ready mark if this was the last background part.
  pub fn mark(&mut self, name: &'static str, micros: u128) {
    if !self.made.insert(name) {
      return;
    }
    // A mark that cannot be written is missing from the report, which the benchmark says; it never stops the app.
    let _ = writeln!(self.file, "{name},{micros}");
    if BACKGROUND.contains(&name) && BACKGROUND.iter().all(|part| self.made.contains(part)) {
      self.mark(BACKGROUND_READY, micros);
    }
  }

  /// Whether the window takes input and the background reads are done.
  pub fn complete(&self) -> bool {
    self.made.contains(INPUT_ACCEPTED) && self.made.contains(BACKGROUND_READY)
  }
}

/// The trace of this process, if the environment asked for one.
fn trace() -> Option<&'static Mutex<Trace>> {
  static TRACE: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();
  TRACE.get_or_init(|| ws_product::env_var("STARTUP_TRACE").and_then(|path| Trace::open(Path::new(&path)).ok()).map(Mutex::new)).as_ref()
}

/// Whether this launch is being measured.
pub fn tracing() -> bool {
  trace().is_some()
}

/// Records that the launch reached `name` now.
pub fn mark(name: &'static str) {
  if let Some(trace) = trace() {
    let micros = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
    trace.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).mark(name, micros);
  }
}

/// Whether the measured launch has reached everything there is to measure.
pub fn complete() -> bool {
  trace().is_some_and(|trace| trace.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).complete())
}
