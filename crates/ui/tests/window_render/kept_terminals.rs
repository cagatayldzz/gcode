//! Terminals the session host kept come back without holding up the window, also after the host failed to answer. A real host
//! stands behind a relay that counts who asks and can hang up on them.

use super::*;
use std::{
  os::unix::net::{UnixListener, UnixStream},
  path::PathBuf,
  sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
  },
  time::Duration,
};

/// The host a window talks to, with one kept terminal for the project `first`.
struct Host {
  data: Scratch,
  first: PathBuf,
  second: PathBuf,
  /// A connection that bypasses the relay, to see what the host holds.
  direct: ws_runtime::Client,
  kept: u64,
  connections: Arc<AtomicUsize>,
  /// How many of the next connections are hung up on.
  failures: Arc<AtomicUsize>,
}

impl Host {
  /// Starts the host and the relay and saves a profile with two projects, the first of them open.
  fn start() -> Self {
    let data = scratch_data_dir();
    let (first, second) = (data.path().join("zephyrine"), data.path().join("quokkas"));
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let list = serde_json::json!({ "projects": [{ "path": first }, { "path": second }], "active": first });
    fs::write(data.path().join("projects.json"), list.to_string()).unwrap();
    let (real, relayed) = (data.path().join("real"), data.path().join("runtime"));
    let server = ws_runtime::Host::bind(&real).unwrap();
    std::thread::spawn(move || server.run().unwrap());
    let mut direct = ws_runtime::Client::connect(&real).unwrap();
    let note = serde_json::json!({ "owner": first, "key": "key" }).to_string();
    let spawn = ws_runtime::Spawn { program: "/bin/cat".into(), note, columns: 80, lines: 24, ..Default::default() };
    let kept = direct.create(&spawn).unwrap();

    fs::create_dir_all(&relayed).unwrap();
    fs::copy(real.join("token"), relayed.join("token")).unwrap();
    let listener = UnixListener::bind(relayed.join("host.sock")).unwrap();
    let (connections, failures) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn({
      let (connections, failures) = (connections.clone(), failures.clone());
      move || {
        for client in listener.incoming().flatten() {
          connections.fetch_add(1, Ordering::SeqCst);
          if failures.load(Ordering::SeqCst) > 0 {
            failures.fetch_sub(1, Ordering::SeqCst);
            continue;
          }
          relay(client, &real);
        }
      }
    });
    // The host already answers, so the program is never started.
    ws_ui::use_session_host_program(Some(data.path().join("unused")));
    Self { data, first, second, direct, kept, connections, failures }
  }

  /// Opens the window and runs nothing it left for later, so that the test sees what happened on the interface thread itself.
  fn open_window(&self, cx: &mut TestAppContext) -> gpui_kit::AnyWindowHandle {
    allow_shell_threads(cx);
    cx.update(|cx| {
      gpui_kit::init(cx);
      ws_ui::init(cx);
      ws_ui::open_window(Profile::default_profile(), cx);
    });
    // The window opens through a task: one task at a time runs until it is there.
    while cx.windows().is_empty() {
      assert!(cx.executor().tick(), "the window never opened");
    }
    cx.windows()[0]
  }

  /// Whether somebody has control of the kept terminal, and how many terminals the host holds for the first project.
  fn state(&mut self) -> (bool, usize) {
    let terminals = self.direct.list().unwrap();
    let kept = terminals.iter().find(|terminal| terminal.id == self.kept).expect("the kept terminal is still there");
    let owner = self.first.to_string_lossy().into_owned();
    (kept.owned, terminals.iter().filter(|terminal| terminal.note.contains(&owner)).count())
  }
}

// Ends the programs of the test and lets later tests use no host.
impl Drop for Host {
  fn drop(&mut self) {
    ws_ui::use_session_host_program(None);
    let _ = self.direct.shutdown(true);
  }
}

/// Carries one connection to the host and back.
fn relay(client: UnixStream, real: &Path) {
  let host = UnixStream::connect(real.join("host.sock")).unwrap();
  for (mut from, mut to) in [(client.try_clone().unwrap(), host.try_clone().unwrap()), (host, client)] {
    std::thread::spawn(move || {
      let _ = std::io::copy(&mut from, &mut to);
      let _ = to.shutdown(std::net::Shutdown::Both);
    });
  }
}

/// Lets the pause before a retry pass.
fn pass_time(cx: &mut TestAppContext) {
  cx.executor().advance_clock(Duration::from_secs(3));
  draw_every_window(cx);
}

/// Whether the window draws a terminal pane.
fn pane_is_shown(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) -> bool {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    has_terminal_pane(window)
  })
  .unwrap()
}

/// A window opens and takes actions before the host is asked, and then shows the kept shell without starting another.
#[gpui_kit::test]
fn the_window_does_not_wait_for_the_host_and_attaches_once(cx: &mut TestAppContext) {
  let mut host = Host::start();
  let handle = host.open_window(cx);
  assert_eq!(host.connections.load(Ordering::SeqCst), 0, "opening the window never talks to the host on the interface thread");
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  draw_every_window(cx);
  assert!(pane_is_shown(cx, handle));
  assert_eq!(host.state(), (true, 1), "the kept shell is shown and no other was started");
  // One connection lists, one attaches. Coming back asks nothing more for this project.
  let asked = host.connections.load(Ordering::SeqCst);
  assert_eq!(asked, 2);
  switch_from_palette(cx, handle, &host.second.clone());
  let asked = host.connections.load(Ordering::SeqCst);
  switch_from_palette(cx, handle, &host.first.clone());
  assert_eq!(host.connections.load(Ordering::SeqCst), asked);
  assert_eq!(host.state(), (true, 1));
}

/// Requests made while the host is being asked add none, the retries end, and the next visit finds the shell.
#[gpui_kit::test]
fn a_host_that_fails_is_asked_a_few_times_and_again_on_the_next_visit(cx: &mut TestAppContext) {
  let mut host = Host::start();
  host.failures.store(3, Ordering::SeqCst);
  let handle = host.open_window(cx);
  draw_every_window(cx);
  // Asking for the terminal while the host is being asked adds no request of its own.
  for _ in 0..3 {
    cx.dispatch_action(handle, ws_ui::ToggleTerminal);
    draw_every_window(cx);
  }
  assert_eq!(host.connections.load(Ordering::SeqCst), 1);
  pass_time(cx);
  pass_time(cx);
  pass_time(cx);
  assert_eq!(host.connections.load(Ordering::SeqCst), 3, "the retries are bounded");
  assert!(!pane_is_shown(cx, handle));
  assert_eq!(host.state(), (false, 1), "no shell is started in place of the kept one");

  switch_from_palette(cx, handle, &host.second.clone());
  switch_from_palette(cx, handle, &host.first.clone());
  assert!(host.connections.load(Ordering::SeqCst) > 3);
  assert_eq!(host.state(), (true, 1));
}

/// A retry that succeeds after the user moved on attaches the shell to its own project only.
#[gpui_kit::test]
fn a_search_that_outlives_a_project_switch_stays_with_its_project(cx: &mut TestAppContext) {
  let mut host = Host::start();
  host.failures.store(1, Ordering::SeqCst);
  let handle = host.open_window(cx);
  draw_every_window(cx);
  switch_from_palette(cx, handle, &host.second.clone());
  pass_time(cx);
  assert_eq!(host.state(), (true, 1));
  assert!(!pane_is_shown(cx, handle), "the other project shows none of it");
  switch_from_palette(cx, handle, &host.first.clone());
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  draw_every_window(cx);
  assert!(pane_is_shown(cx, handle));
  assert_eq!(host.state(), (true, 1));
}

/// A kept shell another window controls is not taken from it.
#[gpui_kit::test]
fn a_terminal_another_window_has_is_left_to_it(cx: &mut TestAppContext) {
  let mut host = Host::start();
  let mut other = ws_runtime::Client::connect(&host.data.path().join("real")).unwrap();
  assert!(other.attach(host.kept, true).unwrap().control);
  let handle = host.open_window(cx);
  draw_every_window(cx);
  assert!(host.state().0);
  assert!(other.input(host.kept, b"still mine\r").is_ok(), "control was not taken over");
  assert!(!pane_is_shown(cx, handle));
}
