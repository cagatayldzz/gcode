//! Runs the real host process and checks that a program keeps running while no client exists, as during a restart of the app.

#![cfg(unix)]

use std::{
  path::Path,
  time::{Duration, Instant},
};
use ws_runtime::{Client, Spawn};

/// Wait for a condition that another process brings about.
fn wait_until(mut ready: impl FnMut() -> bool) -> bool {
  let deadline = Instant::now() + Duration::from_secs(20);
  while Instant::now() < deadline {
    if ready() {
      return true;
    }
    std::thread::sleep(Duration::from_millis(20));
  }
  false
}

#[test]
fn a_running_command_survives_the_client() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("run");
  let host = Path::new(env!("CARGO_BIN_EXE_ws-session-host"));
  // The program waits for a file, so it is certainly still running when the second client arrives.
  let go = data.path().join("go");
  let script = format!("echo started; while [ ! -e '{}' ]; do sleep 0.05; done; echo finished", go.display());
  let id = {
    let mut client = Client::connect_or_launch(&folder, host).unwrap();
    let spawn = Spawn { program: "/bin/sh".into(), args: vec!["-c".into(), script], columns: 80, lines: 24, history: 100, ..Default::default() };
    client.create(&spawn).unwrap()
  };
  let mut client = Client::connect_or_launch(&folder, host).unwrap();
  let listed = client.list().unwrap();
  assert_eq!((listed.len(), listed[0].id, listed[0].exit), (1, id, None));
  assert!(client.shutdown(false).is_err(), "a running program must not be ended without being asked to");
  std::fs::write(&go, "").unwrap();
  assert!(wait_until(|| client.list().unwrap()[0].exit == Some(0)));
  let screen = String::from_utf8_lossy(&client.attach(id, false).unwrap().screen).into_owned();
  assert!(screen.contains("started") && screen.contains("finished"), "{screen}");
  client.shutdown(false).unwrap();
  assert!(wait_until(|| Client::connect(&folder).is_err()), "the host must be gone");
}
