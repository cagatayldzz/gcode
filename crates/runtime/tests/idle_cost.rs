//! Measures what terminals with nothing to say cost the session host. It opens no window, so it can run while the computer is used.

#![cfg(target_os = "macos")]

use std::{process::Command, time::Duration};
use ws_runtime::{Client, Host, Spawn};

/// The idle terminals held while measuring, as many as a few windows with a terminal or two each.
const TERMINALS: usize = 4;

/// How long one measurement lasts, in seconds.
const SECONDS: u64 = 30;

/// Prints the context switches, processor time and energy impact of this process, which holds the host, over an interval in which
/// every terminal is silent. A context switch is what each timed wait that runs out costs.
#[test]
#[ignore = "a measurement; run with --ignored --nocapture"]
fn measure_idle_terminals() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("run");
  let host = Host::bind(&folder).unwrap();
  std::thread::spawn(move || host.run().unwrap());
  let mut client = Client::connect(&folder).unwrap();
  for _ in 0..TERMINALS {
    let spawn = Spawn { program: "/bin/sleep".into(), args: vec!["600".into()], columns: 80, lines: 24, history: 1000, ..Default::default() };
    client.create(&spawn).unwrap();
  }
  // Starting is over before anything is counted.
  std::thread::sleep(Duration::from_secs(3));
  // In delta mode the second sample tells what happened during the interval.
  let output = Command::new("top")
    .args(["-l", "2", "-s", &SECONDS.to_string(), "-c", "d", "-pid", &std::process::id().to_string(), "-stats", "csw,idlew,power,time"])
    .output()
    .unwrap();
  let text = String::from_utf8_lossy(&output.stdout);
  let row = text.lines().rfind(|line| !line.trim().is_empty()).unwrap();
  println!("{TERMINALS} idle terminals over {SECONDS}s: context_switches idle_wakeups energy_impact total_cpu_time = {row}");
  client.shutdown(true).unwrap();
}
