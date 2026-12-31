//! Writing to an assistant never waits for it, whatever the program does, and what waits for it is bounded.

use std::time::{Duration, Instant};
use ws_conversation::{Process, Start, StreamJsonProtocol};

/// A program that never reads its input, like a stuck assistant, started in `folder`.
#[cfg(unix)]
fn deaf(folder: &std::path::Path) -> Start {
  Start {
    program: ("sleep".into(), vec!["60".into()]),
    folder: folder.to_path_buf(),
    environment: Vec::new(),
    relay: None,
    protocol: &StreamJsonProtocol,
  }
}

/// Long pastes are taken at once although the pipe is full, too many of them are refused, and ending the program does not wait.
#[cfg(unix)]
#[test]
fn a_program_that_does_not_read_blocks_neither_sending_nor_ending() {
  let folder = tempfile::tempdir().expect("create a folder");
  let (mut process, _events) = Process::start(&deaf(folder.path())).expect("start");
  // About ten thousand tokens, many times what a pipe holds.
  let paste = "word ".repeat(10_000);
  let began = Instant::now();
  let mut taken = 0;
  while process.send(&paste).is_ok() {
    taken += 1;
    assert!(taken < 1_000, "what waits to be written has no bound");
  }
  assert!(taken > 10, "only {taken} pastes were taken");
  drop(process);
  // Generous for a loaded machine; a blocked write would last as long as the program.
  assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
}
