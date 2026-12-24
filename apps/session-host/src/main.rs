//! Serves the terminals of one folder until a client shuts it down.

/// Run the host for the folder given as the only argument.
#[cfg(unix)]
fn main() -> std::process::ExitCode {
  let mut arguments = std::env::args_os().skip(1);
  let (Some(folder), None) = (arguments.next(), arguments.next()) else {
    eprintln!("Usage: ws-session-host <folder>");
    return std::process::ExitCode::from(2);
  };
  match ws_runtime::serve(std::path::Path::new(&folder)) {
    Ok(()) => std::process::ExitCode::SUCCESS,
    Err(error) => {
      eprintln!("The session host could not run: {error}");
      std::process::ExitCode::FAILURE
    }
  }
}

/// There is no host for this system yet.
#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
  eprintln!("Persistent sessions are not available on this system.");
  std::process::ExitCode::FAILURE
}
