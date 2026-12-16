//! Stopping a `git` program that is running. A caller wraps its operation in [`with_cancel`]; every `git` command the operation
//! runs on that thread then stops when the token is cancelled, so no function needs a parameter of its own for it.

use std::{
  cell::RefCell,
  process::{Command, Stdio},
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
  },
  time::Duration,
};

/// What a stopped operation reports instead of git's output.
pub const CANCELLED: &str = "The operation was cancelled.";

/// How often the watcher looks at the token.
const POLL: Duration = Duration::from_millis(50);

/// A request to stop, shared between the thread that runs an operation and the one that asks for it to end.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

// Asking, checking and watching.
impl CancelToken {
  /// Ask the operation to stop. It cannot be taken back.
  pub fn cancel(&self) {
    self.0.store(true, Ordering::SeqCst);
  }

  /// Whether a stop was asked for.
  pub fn is_cancelled(&self) -> bool {
    self.0.load(Ordering::SeqCst)
  }

  /// Kill the process group `id` leads once the token is cancelled, until the returned guard is dropped.
  pub(crate) fn watch(&self, id: u32) -> Watch {
    let (done, ended) = mpsc::channel::<()>();
    let token = self.clone();
    let thread = std::thread::spawn(move || {
      // The wait ends early when the guard drops its sender.
      while ended.recv_timeout(POLL) == Err(mpsc::RecvTimeoutError::Timeout) {
        if token.is_cancelled() {
          kill_group(id);
          break;
        }
      }
    });
    Watch(Some(done), Some(thread))
  }
}

/// Stops the watcher when the command has ended.
pub(crate) struct Watch(Option<mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);

// The watcher never outlives its command.
impl Drop for Watch {
  /// Close the channel first, so the thread ends and can be joined.
  fn drop(&mut self) {
    self.0.take();
    if let Some(thread) = self.1.take() {
      let _ = thread.join();
    }
  }
}

// The token of the operation this thread is running.
thread_local! {
  static CURRENT: RefCell<Option<CancelToken>> = const { RefCell::new(None) };
}

/// Run `operation` so that the `git` commands it starts on this thread stop when `token` is cancelled. Supported: clone, fetch,
/// pull, push, deleting a remote branch, updating submodules and searching commits. Commands that move refs locally run to the end.
///
/// A stopped `git` leaves the repository as an interrupted one does: its own locks and transactions protect what it holds, and
/// an unfinished merge or rebase stays for the user to continue or abort.
pub fn with_cancel<T>(token: &CancelToken, operation: impl FnOnce() -> T) -> T {
  // Restores the outer token even if the operation panics.
  struct Restore(Option<CancelToken>);
  // Restoring in `drop` covers a panic too.
  impl Drop for Restore {
    // Put back what was current before.
    fn drop(&mut self) {
      CURRENT.with(|current| *current.borrow_mut() = self.0.take());
    }
  }
  let _restore = Restore(CURRENT.with(|current| current.borrow_mut().replace(token.clone())));
  operation()
}

/// The token of the running operation, if it has one.
pub(crate) fn current() -> Option<CancelToken> {
  CURRENT.with(|current| current.borrow().clone())
}

/// Run a prepared `git` command to its end and collect what it wrote, stopping it when the running operation is cancelled.
///
/// This is for commands that only read, or that can be run again after being stopped. Commands that move refs locally (commit,
/// merge, rebase, cherry-pick) do not use it, so that cancelling never leaves them half done.
pub(crate) fn output(command: &mut Command) -> Result<std::process::Output, String> {
  let failed = |error: std::io::Error| format!("Could not run git: {error}");
  let Some(token) = current() else { return command.output().map_err(failed) };
  if token.is_cancelled() {
    return Err(CANCELLED.into());
  }
  own_group(command);
  let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
  let watch = token.watch(child.id());
  let output = child.wait_with_output().map_err(failed);
  drop(watch);
  let output = output?;
  // A command that finished in spite of the request succeeded; only a stopped one is reported as cancelled.
  if !output.status.success() && token.is_cancelled() {
    return Err(CANCELLED.into());
  }
  Ok(output)
}

/// Make the command the leader of a new process group, where the system has them.
pub(crate) fn own_group(command: &mut Command) {
  #[cfg(unix)]
  std::os::unix::process::CommandExt::process_group(command, 0);
  #[cfg(not(unix))]
  let _ = command;
}

/// End a process and everything it started.
fn kill_group(id: u32) {
  #[cfg(unix)]
  let (program, arguments) = ("kill", vec!["-TERM".to_owned(), "--".to_owned(), format!("-{id}")]);
  #[cfg(windows)]
  let (program, arguments) = ("taskkill", vec!["/T".to_owned(), "/F".to_owned(), "/PID".to_owned(), id.to_string()]);
  let _ = Command::new(program).args(arguments).stdout(Stdio::null()).stderr(Stdio::null()).status();
}
