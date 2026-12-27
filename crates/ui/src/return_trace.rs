//! How long a window takes to show the current repository after it is brought back to the front, for the inactive window
//! measurement (`scripts/dev/measure-inactive.sh`). Written only when `<prefix>_RETURN_TRACE` names a file; otherwise every call
//! costs one check.

use std::{fs::OpenOptions, io::Write as _, path::PathBuf, sync::OnceLock, time::Instant};

/// The file the times are appended to, if the environment asked for them.
fn file() -> Option<&'static PathBuf> {
  static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
  FILE.get_or_init(|| ws_product::env_var("RETURN_TRACE").map(PathBuf::from)).as_ref()
}

/// A return to the window that the next new read of the repository answers.
#[derive(Clone, Copy)]
pub(crate) struct Return {
  at: Instant,
  /// The first read that started after the return; an older one in flight does not count.
  read: u64,
}

impl Return {
  /// Notes that the window came back while `started` reads had been started. `None` when nothing is measured.
  pub(crate) fn begin(started: u64) -> Option<Self> {
    file().map(|_| Self { at: Instant::now(), read: started + 1 })
  }

  /// Writes the milliseconds since the return and gives `true` when the read `shown` answers it.
  pub(crate) fn finish(self, shown: u64) -> bool {
    let Some(path) = file().filter(|_| shown >= self.read) else { return false };
    // A time that cannot be written is missing from the report; it never stops the app.
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
      let _ = writeln!(file, "{}", self.at.elapsed().as_secs_f64() * 1000.);
    }
    true
  }
}
