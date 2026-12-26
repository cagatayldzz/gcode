//! A shell owned by the session host, released as a quitting app releases it and shown again.

#![cfg(unix)]

use std::time::{Duration, Instant};
use ws_terminal::{keep_hosted_sessions, InputState, KeptTerminal, Session, SessionHost, SessionOptions};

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

/// What a host that answers holds.
fn kept(host: &SessionHost) -> Vec<KeptTerminal> {
  host.kept().expect("the host answers").expect("a host runs")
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
  assert!(wait_until(|| kept(&host).first().is_some_and(|kept| !kept.in_use)), "the shell must be free again");
  let shell = kept(&host).remove(0);
  assert_eq!((shell.owner.as_path(), shell.ended), (data.path(), false));
  let again = Session::reattach(&host, shell.id, SessionOptions::default(), |_| {}).unwrap();
  assert!(again.redacted_text().contains("kept-42"));
  again.close_kept();
  assert!(kept(&host).is_empty());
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

/// No host, a host that holds nothing and one that does not answer are three different things.
#[test]
fn an_absent_host_is_told_apart_from_an_empty_and_a_failing_one() {
  let data = tempfile::tempdir().unwrap();
  let absent = SessionHost { folder: data.path().join("run"), program: data.path().join("unused") };
  assert_eq!(absent.kept().unwrap(), None);
  let (_data, host) = serve();
  assert_eq!(host.kept().unwrap(), Some(Vec::new()));
  // A listener that hangs up before answering, as a host in trouble would.
  let folder = data.path().join("broken");
  std::fs::create_dir_all(&folder).unwrap();
  std::fs::write(folder.join("token"), "key").unwrap();
  let listener = std::os::unix::net::UnixListener::bind(folder.join("host.sock")).unwrap();
  std::thread::spawn(move || listener.incoming().for_each(drop));
  assert!(SessionHost { folder, program: data.path().join("unused") }.kept().is_err());
  host.shut_down_if_unused();
}

/// A session attached but never shown is released without ending its program.
#[test]
fn a_session_told_to_leave_its_program_running_detaches_on_release() {
  let (data, host) = serve();
  let mut client = ws_runtime::Client::connect(&host.folder).unwrap();
  let note = format!(r#"{{"owner":{:?},"key":"key"}}"#, data.path().to_str().unwrap());
  let spawn = ws_runtime::Spawn { program: "/bin/cat".into(), note, columns: 80, lines: 24, ..Default::default() };
  let id = client.create(&spawn).unwrap();
  let session = Session::reattach(&host, id, SessionOptions::default(), |_| {}).unwrap();
  assert!(kept(&host)[0].in_use, "another window must see it as taken");
  session.leave_running_on_release(true);
  drop(session);
  assert!(wait_until(|| kept(&host).first().is_some_and(|kept| !kept.in_use && !kept.ended)));
  client.close(id).unwrap();
  host.shut_down_if_unused();
}
