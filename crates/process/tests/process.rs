//! Checks that programs run, time out, stop on request and are bounded the same way for every caller.
#![cfg(unix)]

use std::{
  path::{Path, PathBuf},
  thread,
  time::{Duration, Instant},
};
use ws_process::{run, CancelToken, Failure, Invocation};

/// A fixture script, run by the shell so that no file permission is needed.
fn script(name: &str) -> Invocation {
  let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
  Invocation::new("sh").args([path.to_string_lossy().into_owned()])
}

/// Whether the process with this id still exists.
fn alive(id: &str) -> bool {
  run(&Invocation::new("kill").args(["-0", id]), None).is_ok_and(|output| output.success)
}

#[test]
fn a_program_reports_its_output_its_code_and_its_surroundings() {
  let dir = tempfile::tempdir().unwrap();
  let invocation = script("report.sh").args(["hello", "3"]).env("PROCESS_FIXTURE", "set").current_dir(dir.path());
  let output = run(&invocation, None).unwrap();
  assert_eq!((output.code, output.success), (Some(3), false));
  assert!(output.stdout.contains("out:hello") && output.stdout.contains("env:set"));
  assert!(output.stdout.contains(dir.path().canonicalize().unwrap().to_str().unwrap()));
  assert_eq!(output.stderr.trim(), "err:hello");
  assert_eq!(output.last_line(), "err:hello");
  assert!(!output.truncated);
}

#[test]
fn a_missing_program_is_reported_as_not_started() {
  let failure = run(&Invocation::new("this-program-does-not-exist"), None).unwrap_err();
  assert!(matches!(failure, Failure::NotStarted(_)), "{failure:?}");
  assert!(failure.to_string().starts_with("Could not run it:"));
}

#[test]
fn a_program_that_runs_too_long_is_stopped_with_everything_it_started() {
  let dir = tempfile::tempdir().unwrap();
  let pid_file = dir.path().join("helper.pid");
  let started = Instant::now();
  let failure = run(&script("parent.sh").args([pid_file.to_string_lossy().into_owned()]).timeout(Duration::from_millis(300)), None).unwrap_err();
  assert!(matches!(failure, Failure::TimedOut(_)), "{failure:?}");
  assert!(started.elapsed() < Duration::from_secs(10));
  // The helper the script started goes with it.
  let helper = std::fs::read_to_string(&pid_file).unwrap().trim().to_owned();
  let deadline = Instant::now() + Duration::from_secs(5);
  while alive(&helper) && Instant::now() < deadline {
    thread::sleep(Duration::from_millis(50));
  }
  assert!(!alive(&helper), "the helper survived its parent");
}

#[test]
fn a_helper_that_keeps_the_pipes_open_does_not_hold_up_the_call() {
  for limit in [Duration::from_secs(1), Duration::from_secs(60)] {
    let started = Instant::now();
    let output = run(&script("lingering.sh").timeout(limit), None).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
    assert!(output.success);
    assert_eq!(output.stdout.trim(), "hi");
  }
}

#[test]
fn a_stop_request_ends_a_running_program() {
  let dir = tempfile::tempdir().unwrap();
  let token = CancelToken::default();
  let asker = token.clone();
  let stopper = thread::spawn(move || {
    thread::sleep(Duration::from_millis(300));
    asker.cancel();
  });
  let failure = run(&script("parent.sh").args([dir.path().join("pid").to_string_lossy().into_owned()]), Some(&token)).unwrap_err();
  stopper.join().unwrap();
  assert_eq!(failure, Failure::Cancelled);
  assert_eq!(failure.to_string(), ws_process::CANCELLED);
}

#[test]
fn a_stop_asked_before_the_start_means_the_program_never_runs() {
  let dir = tempfile::tempdir().unwrap();
  let marker = dir.path().join("ran");
  let token = CancelToken::default();
  token.cancel();
  assert_eq!(run(&script("marker.sh").args([marker.to_string_lossy().into_owned()]), Some(&token)).unwrap_err(), Failure::Cancelled);
  assert!(!marker.exists());
  // Without a token the same program runs.
  run(&script("marker.sh").args([marker.to_string_lossy().into_owned()]), None).unwrap();
  assert!(marker.exists());
}

#[test]
fn output_beyond_the_limit_is_read_and_dropped_without_blocking_the_program() {
  let output = run(&script("flood.sh").limit(1000), None).unwrap();
  assert!(output.success);
  assert_eq!(output.stdout.len(), 1000);
  assert!(output.truncated);
}
