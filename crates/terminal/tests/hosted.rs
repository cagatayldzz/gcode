//! A shell owned by the session host, released as a quitting app releases it and shown again.

#![cfg(unix)]

use std::time::{Duration, Instant};
use ws_terminal::{keep_hosted_sessions, InputState, Session, SessionHost, SessionOptions};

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

/// A host in a scratch folder, on a thread of the test.
fn serve() -> (tempfile::TempDir, SessionHost) {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("run");
  let server = ws_runtime::Host::bind(&folder).unwrap();
  std::thread::spawn(move || server.run().unwrap());
  // A host answers already, so the program is never started.
  let host = SessionHost { folder: folder.clone(), program: folder.join("unused") };
  (data, host)
}

#[test]
fn a_shell_taken_over_is_read_only_until_control_is_taken_back() {
  let (data, host) = serve();
  let session = Session::spawn_hosted(&host, data.path(), SessionOptions::default(), 80, 24, |_| {}).unwrap();
  let mut other = ws_runtime::Client::connect(&host.folder).unwrap();
  let id = other.list().unwrap()[0].id;
  other.attach(id, false).unwrap();
  other.take_control(id).unwrap();
  assert!(wait_until(|| session.input_state() == InputState::ReadOnly));
  session.write(b"echo discarded-$((40+2))\r".to_vec());
  // The refused size is given to the program once control is back.
  assert!(session.resize(70, 20));
  session.take_control();
  assert!(wait_until(|| session.input_state() == InputState::Open));
  session.write(b"echo size-$(stty size | tr ' ' x)\r".to_vec());
  assert!(wait_until(|| session.redacted_text().contains("size-20x70")), "{}", session.redacted_text());
  assert!(!session.redacted_text().contains("discarded-42"));
  session.close_kept();
  host.shut_down_if_unused();
}

#[test]
fn input_a_busy_program_refuses_is_reported_and_typing_resumes_on_request() {
  let (data, host) = serve();
  let options = SessionOptions { working_directory: Some(data.path().to_owned()), ..SessionOptions::default() };
  let session = Session::spawn_hosted(&host, data.path(), options, 80, 24, |_| {}).unwrap();
  // The program reads nothing until the file `go` appears, and then keeps what it reads.
  session.write(b"/bin/sh -c 'stty raw -echo; echo busy-$((40+2)); while [ ! -f go ]; do sleep 0.1; done; exec cat > received'\r".to_vec());
  assert!(wait_until(|| session.redacted_text().contains("busy-42")));
  // More pieces than the pseudo-terminal and the host's queue hold.
  for _ in 0..600 {
    session.write(vec![b'x'; 1024]);
  }
  assert!(wait_until(|| session.input_state() == InputState::Refused));
  session.write(b"discarded".to_vec());
  std::fs::write(data.path().join("go"), "").unwrap();
  session.resume_input();
  assert!(wait_until(|| session.input_state() == InputState::Open));
  let received = || std::fs::read_to_string(data.path().join("received")).unwrap_or_default();
  // The queue may still be draining, so the program can be busy again for a moment.
  assert!(wait_until(|| {
    session.resume_input();
    if !received().contains("recovered") {
      session.write(b"recovered".to_vec());
      std::thread::sleep(Duration::from_millis(200));
    }
    received().contains("recovered")
  }));
  assert!(!received().contains("discarded"));
  session.close_kept();
  host.shut_down_if_unused();
}
