//! Whether a new shell belongs to the app or to the session host, which keeps it running while the app is closed. See
//! `docs/session-host.md`. Every platform difference is here; elsewhere than on macOS the app owns all its shells.

use std::{io, path::PathBuf, sync::atomic::AtomicBool};
use ws_terminal::{Session, SessionEvent, SessionOptions};

/// The host's executable, shipped next to the app's own.
const PROGRAM: &str = "ws-session-host";

/// The folder of the host inside the data directory.
const FOLDER: &str = "runtime";

#[cfg(unix)]
pub(crate) use ws_terminal::SessionHost;

/// There is no host on this system, so this is never made.
#[cfg(not(unix))]
#[allow(dead_code)]
pub(crate) struct SessionHost;

/// Which process owns the shell of a new terminal.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) enum Owner {
  App,
  /// A new shell in the host, for the project at `project`.
  Host {
    host: SessionHost,
    project: PathBuf,
  },
  /// The shell the host kept under this number.
  Kept {
    host: SessionHost,
    id: u64,
  },
}

/// Set after a start that opened in safe mode: nothing that was kept is brought back by itself.
static SAFE_START: AtomicBool = AtomicBool::new(false);

/// Set once the host could not take a shell, so later terminals do not each wait for it again.
static FAILED: AtomicBool = AtomicBool::new(false);

/// The host new shells go to, when there is one that has not failed in this run.
pub(crate) fn host_for_new_shells() -> Option<SessionHost> {
  host().filter(|_| !FAILED.load(std::sync::atomic::Ordering::Acquire))
}

/// Leave kept terminals alone for the rest of this run.
pub(crate) fn leave_kept_terminals() {
  SAFE_START.store(true, std::sync::atomic::Ordering::Release);
}

/// The executable a test names in place of the one shipped with the app.
static PROGRAM_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Makes the windows of this process use a session host in their data directory, started from `program` when none answers; `None`
/// goes back to the shipped one. For headless tests, which have no app bundle.
pub fn use_session_host_program(program: Option<PathBuf>) {
  *PROGRAM_OVERRIDE.lock().unwrap_or_else(|error| error.into_inner()) = program;
}

/// The host of this data directory, when this build has one.
pub(crate) fn host() -> Option<SessionHost> {
  #[cfg(unix)]
  if let Some(program) = PROGRAM_OVERRIDE.lock().unwrap_or_else(|error| error.into_inner()).clone() {
    return Some(SessionHost { folder: ws_storage::data_dir().join(FOLDER), program });
  }
  #[cfg(target_os = "macos")]
  {
    let program = std::env::current_exe().ok()?.parent()?.join(PROGRAM);
    program.is_file().then(|| SessionHost { folder: ws_storage::data_dir().join(FOLDER), program })
  }
  // The Linux build of the host has not been run and its updater replaces only the app, so shells stay in the app there.
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (PROGRAM, FOLDER);
    None
  }
}

/// The host to bring kept terminals back from; `None` after a safe start.
/// Only Unix has a host that keeps terminals, so only there is anything to bring back.
#[cfg(unix)]
pub(crate) fn host_to_adopt_from() -> Option<SessionHost> {
  host().filter(|_| !SAFE_START.load(std::sync::atomic::Ordering::Acquire))
}

/// Starts or reattaches a session. A new shell the host cannot take is started in the app instead, and the reason comes back
/// with it so that the person learns this terminal will not survive a restart.
pub(crate) fn open(
  owner: Owner,
  options: SessionOptions,
  notify: impl Fn(SessionEvent) + Clone + Send + Sync + 'static,
) -> io::Result<(Session, Option<io::Error>)> {
  match owner {
    Owner::App => Session::spawn(options, 80, 24, notify).map(|session| (session, None)),
    #[cfg(unix)]
    Owner::Host { host, project } => match Session::spawn_hosted(&host, &project, options.clone(), 80, 24, notify.clone()) {
      Ok(session) => Ok((session, None)),
      Err(error) => {
        FAILED.store(true, std::sync::atomic::Ordering::Release);
        Session::spawn(options, 80, 24, notify).map(|session| (session, Some(error)))
      }
    },
    #[cfg(unix)]
    Owner::Kept { host, id } => Session::reattach(&host, id, options, notify).map(|session| (session, None)),
    #[cfg(not(unix))]
    Owner::Host { .. } | Owner::Kept { .. } => Session::spawn(options, 80, 24, notify).map(|session| (session, None)),
  }
}

/// Whether the program of `session` goes on when the app ends.
pub(crate) fn persistent(session: &Session) -> bool {
  #[cfg(unix)]
  {
    session.is_persistent()
  }
  #[cfg(not(unix))]
  {
    let _ = session;
    false
  }
}

/// Ends a kept shell at whose prompt nothing runs, as quitting always did: there is nothing in it to lose.
/// Only Unix has a host that keeps shells, so only there is anything to end.
#[cfg(unix)]
pub(crate) fn end_if_idle(session: &Session) {
  if session.is_persistent() && session.foreground_group_probe().and_then(|group| group()).is_none() {
    session.close_kept();
  }
}
