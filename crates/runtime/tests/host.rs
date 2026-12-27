//! Runs a host in the test process and reaches it over its socket, as the app would.

#![cfg(unix)]

use alacritty_terminal::{
  event::VoidListener,
  grid::Dimensions,
  index::{Column, Line, Point},
  term::{Config, Term},
  vte::ansi::Processor,
};
use std::{
  io::ErrorKind,
  os::unix::fs::PermissionsExt as _,
  path::PathBuf,
  time::{Duration, Instant},
};
use ws_runtime::{Client, Event, Host, Spawn};

/// A host on its own thread, shut down when the test ends.
struct Running {
  _data: tempfile::TempDir,
  folder: PathBuf,
}

impl Drop for Running {
  /// End whatever the test left behind.
  fn drop(&mut self) {
    if let Ok(mut client) = Client::connect(&self.folder) {
      let _ = client.shutdown(true);
    }
  }
}

/// Start a host in a scratch folder.
fn host() -> Running {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("run");
  let host = Host::bind(&folder).unwrap();
  std::thread::spawn(move || host.run().unwrap());
  Running { _data: data, folder }
}

/// A shell script in a terminal of 80 by 24.
fn script(text: &str) -> Spawn {
  Spawn { program: "/bin/sh".into(), args: vec!["-c".into(), text.into()], columns: 80, lines: 24, history: 100_000, ..Default::default() }
}

/// The size of the client's emulator.
struct Size(usize, usize);

impl Dimensions for Size {
  fn total_lines(&self) -> usize {
    self.1
  }

  fn screen_lines(&self) -> usize {
    self.1
  }

  fn columns(&self) -> usize {
    self.0
  }
}

/// What a client shows: the snapshot followed by the output, checked to arrive without a gap.
struct View {
  term: Term<VoidListener>,
  parser: Processor,
  sequence: u64,
}

impl View {
  /// Attach to `id` and draw its current screen.
  fn attach(client: &mut Client, id: u64) -> Self {
    let attached = client.attach(id, true).unwrap();
    let config = Config { scrolling_history: 100_000, ..Config::default() };
    let mut term = Term::new(config, &Size(attached.columns as usize, attached.lines as usize), VoidListener);
    let mut parser: Processor = Processor::new();
    parser.advance(&mut term, &attached.screen);
    Self { term, parser, sequence: attached.sequence }
  }

  /// Apply output for up to `time`, or until the program ends.
  fn follow(&mut self, client: &Client, time: Duration) {
    let deadline = Instant::now() + time;
    while let Ok(event) = client.events().recv_timeout(deadline.saturating_duration_since(Instant::now())) {
      match event {
        Event::Output { sequence, bytes, .. } => {
          assert_eq!(sequence, self.sequence + 1, "a piece of output is missing or repeated");
          self.sequence = sequence;
          self.parser.advance(&mut self.term, &bytes);
        }
        Event::Exited { .. } => return,
        Event::ControlLost { .. } | Event::Foreground { .. } => {}
        Event::Disconnected => panic!("disconnected"),
      }
    }
  }

  /// The history and screen as text.
  fn text(&self) -> String {
    let start = Point::new(Line(-(self.term.grid().history_size() as i32)), Column(0));
    let end = Point::new(Line(self.term.screen_lines() as i32 - 1), Column(self.term.columns() - 1));
    self.term.bounds_to_string(start, end)
  }
}

/// Wait until the listed terminal has ended.
fn wait_for_exit(client: &mut Client, id: u64) -> i32 {
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    if let Some(code) = client.list().unwrap().iter().find(|terminal| terminal.id == id).and_then(|terminal| terminal.exit) {
      return code;
    }
    assert!(Instant::now() < deadline, "the program did not end");
    std::thread::sleep(Duration::from_millis(20));
  }
}

/// The numbered lines a counting script printed, in order.
fn numbers(text: &str) -> Vec<u32> {
  text.lines().filter_map(|line| line.trim().strip_prefix("n=")?.parse().ok()).collect()
}

#[test]
fn output_is_complete_and_in_order_over_many_reconnects() {
  let host = host();
  let id = Client::connect(&host.folder)
    .unwrap()
    .create(&script("i=1; while [ $i -le 4000 ]; do echo \"n=$i\"; if [ $((i % 100)) = 0 ]; then sleep 0.02; fi; i=$((i+1)); done"))
    .unwrap();
  // Three windows attach, read for a moment and leave, again and again, while the program prints.
  std::thread::scope(|scope| {
    for _ in 0..3 {
      scope.spawn(|| {
        for round in 0..15 {
          let mut client = Client::connect(&host.folder).unwrap();
          let mut view = View::attach(&mut client, id);
          view.follow(&client, Duration::from_millis(5 + round));
          let seen = numbers(&view.text());
          // The line being printed at this moment may be incomplete.
          let whole = &seen[..seen.len().saturating_sub(1)];
          assert!(whole.iter().copied().eq(1..=whole.len() as u32), "{seen:?}");
        }
      });
    }
  });
  let mut client = Client::connect(&host.folder).unwrap();
  assert_eq!(wait_for_exit(&mut client, id), 0);
  let view = View::attach(&mut client, id);
  assert_eq!(numbers(&view.text()), (1..=4000).collect::<Vec<_>>());
}

#[test]
fn one_client_at_a_time_types_and_sizes() {
  let host = host();
  let mut first = Client::connect(&host.folder).unwrap();
  let mut second = Client::connect(&host.folder).unwrap();
  let id = first.create(&script("read line; echo \"got $line\"; stty size")).unwrap();
  assert!(first.attach(id, true).unwrap().control);
  assert!(!second.attach(id, true).unwrap().control);
  assert_eq!(second.input(id, b"no\r").unwrap_err().kind(), ErrorKind::PermissionDenied);
  assert_eq!(second.resize(id, 50, 10).unwrap_err().kind(), ErrorKind::PermissionDenied);
  second.take_control(id).unwrap();
  loop {
    match first.events().recv_timeout(Duration::from_secs(5)).expect("told about the loss of control") {
      Event::ControlLost { .. } => break,
      Event::Output { .. } | Event::Foreground { .. } => {}
      event => panic!("{event:?}"),
    }
  }
  assert!(first.input(id, b"no\r").is_err());
  second.resize(id, 50, 10).unwrap();
  second.input(id, b"yes\r").unwrap();
  assert_eq!(wait_for_exit(&mut second, id), 0);
  let text = View::attach(&mut second, id).text();
  assert!(text.contains("got yes") && text.contains("10 50"), "{text}");
  // Control is free again once its owner leaves.
  drop(second);
  let deadline = Instant::now() + Duration::from_secs(5);
  while first.list().unwrap()[0].owned && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(10));
  }
  assert!(first.attach(id, true).unwrap().control);
}

#[test]
fn only_the_user_with_the_key_and_a_matching_version_gets_in() {
  let host = host();
  for file in ["", "host.sock", "token"] {
    let mode = std::fs::metadata(host.folder.join(file)).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "{file}");
  }
  let token = std::fs::read_to_string(host.folder.join("token")).unwrap();
  assert!(Client::connect_with(&host.folder, "wrong", (1, 1)).is_err());
  assert!(Client::connect_with(&host.folder, &token, (2, 3)).is_err());
  // A newer app that still speaks the host's version is accepted.
  assert!(Client::connect_with(&host.folder, &token, (1, 9)).is_ok());
  assert!(Host::bind(&host.folder).is_err(), "a second host must not take the folder over");
}

#[test]
fn programs_get_the_variables_they_were_sent() {
  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  let mut spawn = script("echo \"given=$GIVEN\"");
  spawn.environment = vec![("GIVEN".into(), "value".into())];
  let id = client.create(&spawn).unwrap();
  wait_for_exit(&mut client, id);
  assert!(View::attach(&mut client, id).text().contains("given=value"));
}

#[test]
fn an_ended_terminal_stays_until_it_is_closed_and_is_never_started_again() {
  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  let id = client.create(&script("echo last words; exit 3")).unwrap();
  assert_eq!(wait_for_exit(&mut client, id), 3);
  assert!(View::attach(&mut client, id).text().contains("last words"));
  client.close(id).unwrap();
  assert!(client.list().unwrap().is_empty());
  assert!(client.attach(id, false).unwrap_err().to_string().contains("not started again"));
}

#[test]
fn shutting_down_asks_before_it_ends_running_programs() {
  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  client.create(&script("sleep 60")).unwrap();
  assert!(client.shutdown(false).is_err());
  client.shutdown(true).unwrap();
  let deadline = Instant::now() + Duration::from_secs(5);
  while host.folder.join("host.sock").exists() && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(10));
  }
  assert!(Client::connect(&host.folder).is_err());
}

#[test]
fn a_client_that_stops_reading_is_cut_off_and_holds_nobody_up() {
  use std::{io::Read as _, os::unix::net::UnixStream};
  use ws_runtime::protocol::Frame;

  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  // The program waits for a line, then prints more than the host keeps for one client.
  let id = client.create(&script("read line; head -c 90000000 /dev/zero | tr '\\0' x; echo done")).unwrap();
  let mut stuck = UnixStream::connect(host.folder.join("host.sock")).unwrap();
  // Set while the connection is open: macOS refuses it once the other side has closed.
  stuck.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
  let token = std::fs::read_to_string(host.folder.join("token")).unwrap();
  Frame::new(serde_json::json!({ "request": "hello", "token": token, "oldest": 1, "newest": 1 })).write_to(&mut stuck).unwrap();
  assert!(Frame::read_from(&mut stuck).unwrap().flag("ok"));
  Frame::new(serde_json::json!({ "request": "attach", "id": id, "number": 1 })).write_to(&mut stuck).unwrap();
  assert!(Frame::read_from(&mut stuck).unwrap().flag("ok"));
  client.attach(id, true).unwrap();
  client.detach(id).unwrap();
  client.attach(id, true).unwrap();
  client.input(id, b"go\r").unwrap();
  client.detach(id).unwrap();
  assert_eq!(wait_for_exit(&mut client, id), 0);
  // What was already under way can be read, then the connection is closed.
  let mut rest = Vec::new();
  let ended = stuck.read_to_end(&mut rest);
  assert!(ended.is_ok() && rest.len() < 90_000_000, "{ended:?} {}", rest.len());
}

#[test]
fn a_login_shell_keeps_the_note_and_tells_its_process() {
  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  let spawn = Spawn { login: true, note: "kept".into(), columns: 80, lines: 24, history: 100, ..Default::default() };
  let id = client.create(&spawn).unwrap();
  assert_eq!(client.list().unwrap()[0].note, "kept");
  let attached = client.attach(id, true).unwrap();
  assert_eq!(attached.note, "kept");
  assert!(attached.pid > 0);
  client.close(id).unwrap();
}

/// A terminal that was silent for a while waits longer between its looks at the program; an exit must still be told soon, also
/// when something the program left behind keeps the terminal open, so that nothing but the look can find it.
#[test]
fn a_silent_program_that_ends_is_noticed_soon() {
  let host = host();
  let mut client = Client::connect(&host.folder).unwrap();
  let id = client.create(&script("trap '' HUP; sleep 20 & sleep 2; exit 7")).unwrap();
  let started = Instant::now();
  assert_eq!(wait_for_exit(&mut client, id), 7);
  assert!(started.elapsed() < Duration::from_secs(10), "the exit took {:?}", started.elapsed());
}
