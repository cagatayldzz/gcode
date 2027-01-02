//! Running the SDK's programs with a time limit and a way to stop them, for output that is not text and programs called too often
//! to be written to the activity log.

use std::{
  io::Read,
  process::{Command, Stdio},
  thread,
  time::{Duration, Instant},
};
use ws_process::{CancelToken, CANCELLED};

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(10);

/// Reads a channel to its end on a thread of its own, so that the program never waits on a full pipe.
fn drain(channel: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
  thread::spawn(move || {
    let mut bytes = Vec::new();
    if let Some(mut channel) = channel {
      let _ = channel.read_to_end(&mut bytes);
    }
    bytes
  })
}

/// Runs `command` and answers what it printed. It is stopped when `limit` passes or a stop is asked for.
pub(crate) fn within(command: &mut Command, limit: Duration, cancel: Option<&CancelToken>) -> Result<Vec<u8>, String> {
  if cancel.is_some_and(CancelToken::is_cancelled) {
    return Err(CANCELLED.into());
  }
  // The tools run in the background, so none of them opens a console window on Windows.
  ws_process::hide_console(command);
  let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|error| error.to_string())?;
  let (output, errors) = (drain(child.stdout.take()), drain(child.stderr.take()));
  let deadline = Instant::now() + limit;
  let status = loop {
    if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
      break status;
    }
    let stopped = cancel.is_some_and(CancelToken::is_cancelled);
    if stopped || Instant::now() >= deadline {
      let _ = child.kill();
      let _ = child.wait();
      return Err(if stopped { CANCELLED.into() } else { format!("It did not answer within {} seconds.", limit.as_secs().max(1)) });
    }
    thread::sleep(POLL);
  };
  if status.success() {
    Ok(output.join().unwrap_or_default())
  } else {
    Err(String::from_utf8_lossy(&errors.join().unwrap_or_default()).trim().to_owned())
  }
}
