//! What a conversation does with waiting messages and with the reader's place when a turn ends, driven through the real window
//! and a stand-in assistant.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_storage::Profile;

/// A scratch data directory with one trusted project, held by one test at a time: `<prefix>_DATA_DIR` belongs to the process.
struct Scratch {
  dir: tempfile::TempDir,
  _turn: MutexGuard<'static, ()>,
}

impl Scratch {
  /// The folder the conversations work in.
  fn project(&self) -> PathBuf {
    self.dir.path().join("project")
  }

  /// The messages the stand-in assistant was given, in order.
  fn sent(&self) -> Vec<String> {
    fs::read_to_string(self.project().join("sent.log")).unwrap_or_default().lines().map(str::to_string).collect()
  }
}

/// Opens a window on a new conversation with the stand-in assistant.
fn open_conversation(cx: &mut TestAppContext) -> (Scratch, AnyWindowHandle) {
  static TURN: Mutex<()> = Mutex::new(());
  let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let dir = tempfile::tempdir().expect("create a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), dir.path());
  let data = Scratch { dir, _turn: turn };
  let project = data.project();
  fs::create_dir(&project).expect("create the project");
  let root = data.dir.path();
  fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&root.join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project.canonicalize().unwrap());
  trust.save(&root.join("trust.json")).unwrap();
  // The stand-in runs as a program of its own, outside the test's scheduler.
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw(cx);
  (data, handle)
}

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Writes a message into the box and presses Enter.
fn say(cx: &mut TestAppContext, handle: AnyWindowHandle, message: &str) {
  cx.simulate_input(handle, message);
  draw(cx);
  cx.simulate_keystrokes(handle, "enter");
  draw(cx);
}

/// Draws until `done`, for what the stand-in does in its own time.
fn wait(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let deadline = Instant::now() + Duration::from_secs(30);
  while !done(cx) {
    assert!(Instant::now() < deadline, "timed out waiting for {what}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  draw(cx);
}

/// Whether an element with this id is drawn.
fn shows(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> bool {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.elements().iter().any(|element| format!("{:?}", element.path()).contains(id))
  })
  .unwrap()
}

/// Waits until the turn is over: the button that stops it has given way to the one that sends.
fn wait_for_the_turn_to_end(cx: &mut TestAppContext, handle: AnyWindowHandle) {
  wait(cx, "the turn to end", |cx| !shows(cx, handle, "chat-stop"));
}

/// A message written during a turn goes by itself when that turn completes.
#[gpui_kit::test]
fn a_queued_message_follows_a_completed_turn(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "first");
  say(cx, handle, "second");
  wait(cx, "both messages", |_| data.sent().len() == 2);
  assert_eq!(data.sent(), ["first", "second"]);
}

/// An assistant that rested long enough is ended, and the next message starts another.
#[gpui_kit::test]
fn an_idle_assistant_is_ended_and_started_again(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  let starts = || fs::read_to_string(data.project().join("starts.log")).unwrap_or_default().lines().count();
  say(cx, handle, "first");
  wait(cx, "the first answer", |_| data.sent().len() == 1);
  wait_for_the_turn_to_end(cx, handle);
  // Well within the limit the same process takes the next message.
  cx.executor().advance_clock(Duration::from_secs(60));
  say(cx, handle, "second");
  wait(cx, "the second message", |_| data.sent().len() == 2);
  wait_for_the_turn_to_end(cx, handle);
  assert_eq!(starts(), 1);
  cx.executor().advance_clock(Duration::from_secs(31 * 60));
  draw(cx);
  say(cx, handle, "third");
  wait(cx, "the third message", |_| data.sent().len() == 3);
  assert_eq!(starts(), 2);
}

/// A turn that ends in an error keeps the queue back, and the user sends it.
#[gpui_kit::test]
fn a_queued_message_is_kept_after_a_failed_turn(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "fail");
  say(cx, handle, "second");
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-unsent-send"));
  assert_eq!(data.sent(), ["fail"]);
  cx.update_window(handle, |_, window, cx| window.click(("chat-unsent-send", 0_usize), cx)).unwrap();
  wait(cx, "the kept message", |_| data.sent().len() == 2);
  assert_eq!(data.sent(), ["fail", "second"]);
}

/// Stopping a turn keeps the queue back, and the user can throw it away.
#[gpui_kit::test]
fn a_queued_message_is_kept_after_a_stopped_turn(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "hold");
  say(cx, handle, "second");
  wait(cx, "the first message", |_| data.sent() == ["hold"]);
  // The message box is empty, so Escape stops the turn.
  cx.simulate_keystrokes(handle, "escape");
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-unsent-send"));
  cx.update_window(handle, |_, window, cx| window.click(("chat-unsent-discard", 0_usize), cx)).unwrap();
  draw(cx);
  assert!(!shows(cx, handle, "chat-unsent-send"));
  assert_eq!(data.sent(), ["hold"]);
}

/// A write that fails ends the turn like any other failure: what waited for it is kept back.
#[gpui_kit::test]
fn a_turn_ends_when_the_assistant_cannot_be_reached(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "deaf");
  say(cx, handle, "second");
  wait(cx, "the assistant to hang up", |_| data.project().join("deaf").exists());
  // Asking it to stop is the write that fails.
  cx.simulate_keystrokes(handle, "escape");
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-unsent-send"));
  assert!(!shows(cx, handle, "chat-stop"));
}

/// An assistant that cannot be started leaves no turn running, and the transcript says why.
#[gpui_kit::test]
fn a_turn_ends_when_the_assistant_cannot_be_started(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  // A process cannot start in a folder that is gone.
  fs::remove_dir_all(data.project()).unwrap();
  fs::write(data.project(), "").unwrap();
  say(cx, handle, "first");
  let saved = || ws_conversation::load_all(&data.dir.path().join("conversations"));
  let told = |item: &ws_conversation::Item| matches!(item, ws_conversation::Item::Notice { text } if text.starts_with("Could not start"));
  wait(cx, "the reason", |_| saved().iter().any(|conversation| conversation.items.iter().any(told)));
  assert!(!shows(cx, handle, "chat-stop"));
}

/// A reader who scrolled up a little stays there while the reply arrives and the turn ends.
#[gpui_kit::test]
fn a_small_scroll_up_is_not_undone_by_the_reply(cx: &mut TestAppContext) {
  let (_data, handle) = open_conversation(cx);
  say(cx, handle, "long");
  wait_for_the_turn_to_end(cx, handle);
  say(cx, handle, "again");
  // Where the first message stands says how far the list is scrolled.
  let top = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.find("chat-edit-0").bounds().top()
    })
    .unwrap()
  };
  let at_end = top(cx);
  cx.update_window(handle, |_, window, cx| {
    let wheel = gpui_kit::ScrollEvent {
      position: window.find("message-box").bounds().origin + gpui_kit::point(gpui_kit::px(100.), gpui_kit::px(-100.)),
      delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(50.))),
      ..Default::default()
    };
    window.dispatch_event(gpui_kit::InputEvent::to_platform_input(wheel), cx);
  })
  .unwrap();
  draw(cx);
  let scrolled = top(cx);
  assert!(scrolled > at_end, "the wheel moves toward the start: {at_end:?} and {scrolled:?}");
  wait_for_the_turn_to_end(cx, handle);
  draw(cx);
  assert_eq!(top(cx), scrolled, "the reader stays where they were");
}

/// Runs `git` in the folder and returns what it printed; fails the test when it fails.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = std::process::Command::new("git").arg("-C").arg(root).args(arguments).output().expect("run git");
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A commit that only `origin` has is offered to the user, who brings the folder up to it with one press.
#[gpui_kit::test]
fn a_base_behind_origin_is_shown_and_updated_on_request(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  let project = data.project();
  git(&project, &["init", "-q", "--initial-branch=main"]);
  for (name, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&project, &["config", name, value]);
  }
  fs::write(project.join("a.txt"), "old\n").unwrap();
  git(&project, &["add", "a.txt"]);
  git(&project, &["commit", "-qm", "First"]);
  // Stands for what a fetch brought: one more commit on origin than the folder has.
  fs::write(project.join("a.txt"), "new\n").unwrap();
  git(&project, &["commit", "-qam", "Second"]);
  git(&project, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
  git(&project, &["reset", "-q", "--hard", "HEAD~1"]);
  // A first message opens the conversation, which looks at its folder.
  say(cx, handle, "first");
  wait(cx, "the note", |cx| shows(cx, handle, "chat-update-base"));
  wait_for_the_turn_to_end(cx, handle);
  wait(cx, "the button", |cx| shows(cx, handle, "chat-update-base"));
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "old\n", "nothing moves without the user");
  cx.update_window(handle, |_, window, cx| window.click("chat-update-base", cx)).unwrap();
  wait(cx, "the base to move", |cx| !shows(cx, handle, "chat-update-base"));
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "new\n");
  assert_eq!(git(&project, &["rev-parse", "main"]), git(&project, &["rev-parse", "origin/main"]));
}
