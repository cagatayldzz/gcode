//! What a conversation does around its turns: where the list stays, when queued messages are sent and that a turn that began also
//! ends. A script stands in for the assistant.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_storage::Profile;

/// A window on a trusted project whose assistant is the stand-in.
struct Desk {
  data: tempfile::TempDir,
  project: PathBuf,
  handle: Option<AnyWindowHandle>,
  _turn: MutexGuard<'static, ()>,
}

impl Desk {
  /// Prepares the data directory and the project. `<prefix>_DATA_DIR` belongs to the whole process, so the tests take turns.
  fn new(command: &Path) -> Self {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let data = tempfile::tempdir().unwrap();
    std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
    let project = data.path().join("project");
    fs::create_dir(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let mut projects = ws_storage::ProjectList::default();
    projects.add(project.clone());
    projects.save(&data.path().join("projects.json")).unwrap();
    let mut trust = ws_storage::Trust::default();
    trust.trust(&project);
    trust.save(&data.path().join("trust.json")).unwrap();
    let mut preferences = ws_storage::Preferences { welcome_shown: true, branch_after_turn: true, merge_after_turn: false, ..Default::default() };
    preferences.agents.default_agent = "claude".into();
    let claude = ws_storage::AgentProvider { command: command.display().to_string(), ..Default::default() };
    preferences.agents.providers.insert("claude".into(), claude);
    preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
    preferences.save(&data.path().join("preferences.json")).unwrap();
    Self { data, project, handle: None, _turn: turn }
  }

  /// Opens the window.
  fn open(&mut self, cx: &mut TestAppContext) {
    // The stand-in and a shell wake the app from threads of their own.
    cx.executor().allow_parking();
    cx.update(|cx| {
      gpui_kit::init(cx);
      ws_ui::init(cx);
      ws_ui::open_window(Profile::default_profile(), cx);
    });
    draw(cx);
    self.handle = Some(cx.windows()[0]);
  }

  /// The window that was opened.
  fn handle(&self) -> AnyWindowHandle {
    self.handle.expect("the window is open")
  }

  /// Writes a message in the focused box and presses Enter.
  fn say(&self, message: &str, cx: &mut TestAppContext) {
    cx.simulate_input(self.handle(), message);
    draw(cx);
    cx.simulate_keystrokes(self.handle(), "enter");
    draw(cx);
  }

  /// How many messages reached the assistant.
  fn received(&self) -> usize {
    fs::read_to_string(self.project.join("received")).map_or(0, |text| text.lines().count())
  }

  /// The saved conversations as text, for looking up what they hold.
  fn saved(&self) -> Vec<ws_conversation::Conversation> {
    ws_conversation::load_all(&self.data.path().join("conversations"))
  }

  /// Whether the transcript has the given part.
  fn transcript_has(&self, part: &str) -> bool {
    self.saved().iter().any(|conversation| format!("{:?}", conversation.items).contains(part))
  }
}

/// Draws every window after what waits has run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).unwrap();
  }
  cx.run_until_parked();
}

/// Draws until the condition holds; the stand-in runs in real time.
fn wait(cx: &mut TestAppContext, what: &str, mut condition: impl FnMut(&mut TestAppContext) -> bool) {
  let deadline = Instant::now() + Duration::from_secs(30);
  while !condition(cx) {
    assert!(Instant::now() < deadline, "timed out waiting for {what}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
}

/// Gives a message that should not be sent the time to arrive anyway.
fn settle(cx: &mut TestAppContext) {
  for _ in 0..15 {
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
}

/// The stand-in of this file.
fn stand_in() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh")
}

/// Whether the first held message can be sent.
fn offers_held(desk: &Desk, cx: &mut TestAppContext) -> bool {
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    window.try_find(("chat-send-held", 0usize)).is_some()
  })
  .unwrap()
}

/// Starts a conversation whose first turn still runs, with one message queued behind it.
fn with_a_queued_message(first: &str, cx: &mut TestAppContext) -> Desk {
  let mut desk = Desk::new(&stand_in());
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::NewThread);
  draw(cx);
  desk.say(first, cx);
  wait(cx, "the first message", |_| desk.received() == 1);
  desk.say("second", cx);
  assert_eq!(desk.received(), 1, "it waits for the turn");
  desk
}

/// A turn that completes sends the queued message on its own.
#[gpui_kit::test]
fn a_completed_turn_sends_the_queued_message(cx: &mut TestAppContext) {
  let desk = with_a_queued_message("gated", cx);
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the queued message", |_| desk.received() == 2);
}

/// A turn the user stopped holds the queue until they send it, even when it ends without an error.
#[gpui_kit::test]
fn a_stopped_turn_holds_the_queue(cx: &mut TestAppContext) {
  let desk = with_a_queued_message("holdon", cx);
  cx.simulate_keystrokes(desk.handle(), "escape");
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  settle(cx);
  assert_eq!(desk.received(), 1, "nothing is sent after a stop");
  assert!(offers_held(&desk, cx));
  cx.update_window(desk.handle(), |_, window, cx| window.click(("chat-send-held", 0usize), cx)).unwrap();
  wait(cx, "the held message", |_| desk.received() == 2);
  assert!(!offers_held(&desk, cx));
}

/// A turn that failed holds the queue, so that each message does not run into the same error.
#[gpui_kit::test]
fn a_failed_turn_holds_the_queue(cx: &mut TestAppContext) {
  let desk = with_a_queued_message("refuse", cx);
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the error", |_| desk.transcript_has("Usage limit reached"));
  settle(cx);
  assert_eq!(desk.received(), 1);
  assert!(offers_held(&desk, cx));
}

/// Where the first message of the conversation is drawn, taken from the button under it.
fn first_message_top(desk: &Desk, cx: &mut TestAppContext) -> gpui_kit::Pixels {
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    window.find("chat-copy-0").bounds().origin.y
  })
  .unwrap()
}

/// Scrolling up a little during a reply stays put while more arrives and when the turn ends.
#[gpui_kit::test]
fn reading_back_is_not_undone_by_the_reply_or_the_end_of_the_turn(cx: &mut TestAppContext) {
  let mut desk = Desk::new(&stand_in());
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::NewThread);
  draw(cx);
  desk.say("longreply", cx);
  wait(cx, "a reply longer than the window", |cx| first_message_top(&desk, cx) < gpui_kit::Pixels::ZERO);
  let at_end = first_message_top(&desk, cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    use gpui_kit::InputEvent as _;

    window.render_frame(cx);
    // Above the message box, where only the messages are.
    let below = window.find("message-box").bounds();
    let position = gpui_kit::point(below.center().x, below.origin.y - gpui_kit::px(100.));
    window.pointer_move(position, None, cx);
    let up = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::Pixels::ZERO, gpui_kit::px(10.)));
    window.dispatch_event(gpui_kit::ScrollWheelEvent { position, delta: up, ..Default::default() }.to_platform_input(), cx);
    window.render_frame(cx);
  })
  .unwrap();
  draw(cx);
  let read = first_message_top(&desk, cx);
  assert!(read > at_end, "the list moved toward its start");
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  settle(cx);
  assert_eq!(first_message_top(&desk, cx), read);
}

/// A project with a change that a conversation has not committed yet, so that the end of its next turn commits it to a branch.
fn with_an_uncommitted_change(command: &Path) -> Desk {
  let desk = Desk::new(command);
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git").arg("-C").arg(&desk.project).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  };
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  // The files of the stand-in are no work of the conversation.
  fs::write(desk.project.join(".gitignore"), "received\ndeafen\ndeaf\n").unwrap();
  fs::write(desk.project.join("a.txt"), "before\n").unwrap();
  git(&["add", "."]);
  git(&["commit", "-m", "First"]);
  fs::write(desk.project.join("a.txt"), "after\n").unwrap();
  desk
}

/// Clicks a point of the window.
fn click_at(window: &mut gpui_kit::Window, point: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut gpui_kit::App) {
  window.pointer_move(point, None, cx);
  window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
  window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
}

/// Opens a window on a saved conversation whose change still waits, from its card on the Activity page.
fn open_with_claimed_change(desk: &mut Desk, assistant: &str, cx: &mut TestAppContext) {
  let mut conversation = ws_conversation::Conversation::new(desk.project.clone(), desk.project.clone(), assistant);
  // Only a conversation with something said is listed.
  conversation.said("earlier");
  conversation.apply(ws_conversation::Event::Finished { milliseconds: 1, window: None, error: None });
  conversation.touch(vec![desk.project.join("a.txt")]);
  ws_conversation::save(&desk.data.path().join("conversations"), &conversation).unwrap();
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::ToggleFullTerminal);
  draw(cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    // Activity is the first button of the rail, which is plain elements and so is clicked by position.
    let title = window.find("title-bar").bounds();
    let terminal = window.find("terminal-full-toggle").bounds();
    let point = gpui_kit::point(terminal.center().x, title.bottom() + gpui_kit::rems(1.75).to_pixels(window.rem_size()));
    click_at(window, point, cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-"));
    let point = card.expect("the card of the conversation").bounds().center();
    click_at(window, point, cx);
  })
  .unwrap();
  draw(cx);
  // Until the drawer has slid in, its box is outside the window.
  cx.executor().advance_clock(Duration::from_millis(250));
  draw(cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw(cx);
}

/// Waits for the commit that the end of a turn makes.
fn wait_for_the_commit(desk: &Desk, cx: &mut TestAppContext) {
  wait(cx, "the commit of the ended turn", |_| desk.saved().iter().any(|conversation| conversation.open_branch().is_some()));
}

/// A turn whose assistant cannot be started is reported as ended, so the folder is looked after as after any turn.
#[gpui_kit::test]
fn a_start_that_fails_ends_the_turn(cx: &mut TestAppContext) {
  let mut desk = with_an_uncommitted_change(&stand_in());
  // An assistant that is not offered any more: there is nothing to start.
  open_with_claimed_change(&mut desk, "removed", cx);
  desk.say("hello", cx);
  wait_for_the_commit(&desk, cx);
  assert!(desk.transcript_has("Could not start"), "the start is what failed: {:?}", desk.saved());
}

/// A turn whose message cannot be written is reported as ended too.
#[gpui_kit::test]
fn a_write_that_fails_ends_the_turn(cx: &mut TestAppContext) {
  let mut desk = with_an_uncommitted_change(&stand_in());
  fs::write(desk.project.join("deafen"), "").unwrap();
  open_with_claimed_change(&mut desk, "claude", cx);
  // Opening the list of commands starts the assistant without a turn.
  cx.simulate_input(desk.handle(), "/");
  draw(cx);
  wait(cx, "the assistant to stop reading", |_| desk.project.join("deaf").exists());
  cx.simulate_keystrokes(desk.handle(), "backspace");
  draw(cx);
  desk.say("hello", cx);
  wait_for_the_commit(&desk, cx);
  assert!(desk.transcript_has("cannot be reached"), "the write is what failed: {:?}", desk.saved());
}
