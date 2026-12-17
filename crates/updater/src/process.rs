//! Runs updater subprocesses and transfers release data with the application user agent.

use crate::UpdateError;
use std::{path::Path, time::Duration};

/// The longest a system tool of the updater may run: above curl's own longest limit, so curl reports its own timeout first.
const RUN_LIMIT: Duration = Duration::from_secs(1200);

/// Runs a system tool and returns its combined output, or an error with that
/// output when it exits unsuccessfully.
pub fn run(program: &str, args: &[&str]) -> Result<String, UpdateError> {
  // A tool that hangs must not hold an update forever; a download has its own, longer limit in curl itself.
  let invocation = ws_process::Invocation::new(program).args(args.iter().copied()).timeout(RUN_LIMIT);
  let output = ws_process::run(&invocation, None).map_err(|failure| UpdateError::new(format!("Could not run {program}: {}", failure.detail())))?;
  let mut text = output.stdout;
  text.push_str(&output.stderr);
  if output.success {
    Ok(text)
  } else {
    Err(UpdateError::new(format!("{program} failed: {}", text.trim().chars().take(400).collect::<String>())))
  }
}

/// The user agent of the update requests: the product name and version.
fn user_agent() -> String {
  format!("{}/{}", ws_product::NAME, env!("CARGO_PKG_VERSION"))
}

/// The system's curl: Windows ships it as `curl.exe` on the path.
const CURL: &str = if cfg!(windows) { "curl.exe" } else { "/usr/bin/curl" };

/// HTTPS GET through curl; returns the status code and body. Redirects stay on HTTPS.
pub fn get(url: &str) -> Result<(u16, String), UpdateError> {
  let output = run(
    CURL,
    &[
      "--proto",
      "=https",
      "--proto-redir",
      "=https",
      "--tlsv1.2",
      "-sSL",
      "--connect-timeout",
      "15",
      "--max-time",
      "45",
      "--user-agent",
      &user_agent(),
      "-H",
      "Accept: application/vnd.github+json",
      "--write-out",
      "\n%{http_code}",
      url,
    ],
  )?;
  let (body, status) = output.trim_end().rsplit_once('\n').ok_or_else(|| UpdateError::new("Unexpected response from GitHub."))?;
  let status = status.trim().parse().map_err(|_| UpdateError::new("Unexpected response from GitHub."))?;
  Ok((status, body.to_string()))
}

/// Downloads `url` to `destination`, failing on HTTP errors.
pub fn download(url: &str, destination: &Path) -> Result<(), UpdateError> {
  let destination = destination.to_string_lossy();
  run(
    CURL,
    &[
      "--proto",
      "=https",
      "--proto-redir",
      "=https",
      "--tlsv1.2",
      "-fSL",
      "--connect-timeout",
      "15",
      "--max-time",
      "900",
      "--user-agent",
      &user_agent(),
      "--output",
      &destination,
      url,
    ],
  )
  .map(|_| ())
}
