//! Stopping a `git` program that is running. A caller wraps its operation in [`with_cancel`]; every `git` command the operation
//! runs on that thread then stops when the token is cancelled, so no function needs a parameter of its own for it.

use std::{
  cell::RefCell,
  process::{Command, Stdio},
};

pub use ws_process::{own_group, CancelToken, CANCELLED};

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
