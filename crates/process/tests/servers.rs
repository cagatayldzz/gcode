//! Reading what the system says about listening programs.

use ws_process::{descendants, may_stop, parse_folders, parse_sockets};

/// Sockets, folders and the process tree are read from the programs' field output.
#[test]
fn listening_programs_are_read() {
  let sockets = parse_sockets("p41\ncnode\nf23\nn*:3000\np57\ncpostgres\nn127.0.0.1:5432\nn[::1]:5432\n");
  assert_eq!(sockets[0], (41, "node".to_string(), 3000));
  assert_eq!(sockets.len(), 3);
  assert_eq!(parse_folders("p41\nfcwd\nn/work/app\n")[&41], std::path::PathBuf::from("/work/app"));
  let ours = descendants("10 1\n11 10\n  12   11\n13 1\n", 10);
  assert!(ours.contains(&11) && ours.contains(&12) && !ours.contains(&13));
}

/// Only what the app's shells and assistants started may be stopped, and never an assistant.
#[test]
fn only_a_server_started_under_a_shell_may_be_stopped() {
  // The app is 1; 10 is its shell or assistant, 11 a server started there, 12 an assistant started there; 99 is somebody else's.
  let table = "10 1\n11 10\n12 10\n99 2\n";
  assert!(may_stop(11, "node", table, 1));
  assert!(!may_stop(10, "node", table, 1), "a direct child is a shell or an assistant");
  assert!(!may_stop(12, "claude", table, 1), "an assistant is left running");
  assert!(!may_stop(12, "cursor-ag", table, 1), "its name cut to what the system reports");
  assert!(!may_stop(99, "node", table, 1), "not started by the app");
}

/// A server started under a shell is listed for its folder, stopped on request, and its shell ends by itself afterwards.
#[cfg(target_os = "macos")]
#[test]
fn a_server_started_under_a_shell_is_stopped() {
  let folder = tempfile::tempdir().unwrap();
  let folder_path = folder.path().canonicalize().unwrap();
  let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/server.sh");
  let mut shell = std::process::Command::new("sh").arg(script).current_dir(&folder_path).spawn().unwrap();
  let started = std::time::Instant::now();
  let server = loop {
    if let Some(server) = ws_process::listening(&folder_path).into_iter().next() {
      break server;
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "the server never listened");
    std::thread::sleep(std::time::Duration::from_millis(100));
  };
  assert!(server.stoppable);
  ws_process::stop_server(&folder_path, server.port).unwrap();
  assert!(ws_process::listening(&folder_path).is_empty());
  assert!(shell.wait().unwrap().success());
  assert!(ws_process::stop_server(&folder_path, server.port).is_err(), "nothing is left to stop");
}
