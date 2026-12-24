//! A shell owned by the session host, released as a quitting app releases it and shown again.

#![cfg(unix)]

use std::time::{Duration, Instant};
use ws_terminal::{keep_hosted_sessions, Session, SessionHost, SessionOptions};

/// Wait for a condition that the shell brings about.
fn wait_until(mut ready: impl FnMut() -> bool) -> bool {
  let deadline = Instant::now() + Duration::from_secs(30);
  while Instant::now() < deadline {
    if ready() {
      return true;
    }
    std::thread::sleep(Duration::from_millis(20));
  }
  false
}

#[test]
fn a_released_shell_is_found_and_shown_again() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("run");
  let server = ws_runtime::Host::bind(&folder).unwrap();
  std::thread::spawn(move || server.run().unwrap());
  // A host answers already, so the program is never started.
  let host = SessionHost { folder: folder.clone(), program: folder.join("unused") };
  let session = Session::spawn_hosted(&host, data.path(), SessionOptions::default(), 80, 24, |_| {}).unwrap();
  assert!(session.is_persistent());
  // The arithmetic keeps the typed line from being mistaken for the output.
  session.write(b"echo kept-$((40+2))\r".to_vec());
  assert!(wait_until(|| session.redacted_text().contains("kept-42")));
  keep_hosted_sessions();
  drop(session);
  assert!(wait_until(|| host.kept().first().is_some_and(|kept| !kept.in_use)), "the shell must be free again");
  let kept = host.kept().remove(0);
  assert_eq!((kept.owner.as_path(), kept.ended), (data.path(), false));
  let again = Session::reattach(&host, kept.id, SessionOptions::default(), |_| {}).unwrap();
  assert!(again.redacted_text().contains("kept-42"));
  again.close_kept();
  assert!(host.kept().is_empty());
  host.shut_down_if_unused();
}
