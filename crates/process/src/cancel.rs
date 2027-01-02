//! A request to stop a running program, shared between the thread that runs it and the one that asks for it to end.

use std::{
  process::{Command, Stdio},
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
  },
  time::Duration,
};

/// What a stopped operation reports instead of the program's output.
pub const CANCELLED: &str = "The operation was cancelled.";

/// How often the watcher looks at the token.
const POLL: Duration = Duration::from_millis(50);

/// A request to stop. Cloning gives another handle to the same request.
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

  /// The request as the plain atomic that older cancellable code (a search) takes.
  pub fn as_atomic(&self) -> &AtomicBool {
    &self.0
  }

  /// Kill the process group `id` leads once the token is cancelled, until the returned guard is dropped.
  pub fn watch(&self, id: u32) -> Watch {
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

/// Stops the watcher when the program has ended.
pub struct Watch(Option<mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);

// The watcher never outlives its program.
impl Drop for Watch {
  /// Close the channel first, so the thread ends and can be joined.
  fn drop(&mut self) {
    self.0.take();
    if let Some(thread) = self.1.take() {
      let _ = thread.join();
    }
  }
}

/// End a process and everything it started.
pub(crate) fn kill_group(id: u32) {
  #[cfg(unix)]
  let (program, arguments) = ("kill", vec!["-TERM".to_owned(), "--".to_owned(), format!("-{id}")]);
  #[cfg(windows)]
  let (program, arguments) = ("taskkill", vec!["/T".to_owned(), "/F".to_owned(), "/PID".to_owned(), id.to_string()]);
  let mut command = Command::new(program);
  command.args(arguments).stdout(Stdio::null()).stderr(Stdio::null());
  // Stopping a program must not show a window.
  crate::hide_console(&mut command);
  let _ = command.status();
}
