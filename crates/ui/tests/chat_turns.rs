//! What a conversation does around its turns, driven through the real window and a stand-in assistant: where the list stays, when
//! queued messages are sent, that a turn that began also ends, when an idle assistant is ended and how a base behind `origin` is
//! brought forward. The messages and files of a test steer the stand-in.

// The stand-in for the service that writes commit messages.
#[path = "common/commit_service.rs"]
mod commit_service;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_storage::Profile;

/// `<prefix>_DATA_DIR` belongs to the whole process, so every test of this file takes its turn here.
static TURN: Mutex<()> = Mutex::new(());

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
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
  open_conversation_with(cx, "claude", "claude_turns.sh")
}

/// Opens a window on a new conversation of the assistant `id`, played by the stand-in `fixture`.
fn open_conversation_with(cx: &mut TestAppContext, id: &str, fixture: &str) -> (Scratch, AnyWindowHandle) {
  open_conversation_set(cx, id, fixture, |_| {})
}

/// The same with the user's settings changed by `set` before the app reads them.
fn open_conversation_set(cx: &mut TestAppContext, id: &str, fixture: &str, set: fn(&mut ws_storage::Preferences)) -> (Scratch, AnyWindowHandle) {
  let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let dir = tempfile::tempdir().expect("create a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), dir.path());
  let data = Scratch { dir, _turn: turn };
  let project = data.project();
  fs::create_dir(&project).expect("create the project");
  let root = data.dir.path();
  fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = id.into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
  for other in ["claude", "codex"] {
    let provider = ws_storage::AgentProvider { disabled: other != id, ..Default::default() };
    preferences.agents.providers.insert(other.into(), provider);
  }
  preferences.agents.providers.get_mut(id).expect("a known assistant").command = program.display().to_string();
  set(&mut preferences);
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

/// Writes a message into the box and presses Enter.
fn say(cx: &mut TestAppContext, handle: AnyWindowHandle, message: &str) {
  cx.simulate_input(handle, message);
  draw(cx);
  cx.simulate_keystrokes(handle, "enter");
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

/// A model picked while a turn runs leaves that turn alone and starts with the next message.
#[gpui_kit::test]
fn a_model_picked_during_a_turn_starts_with_the_next_message(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "hold");
  wait(cx, "the first message", |_| data.sent() == ["hold"]);
  let models = || ws_conversation::load_all(&data.dir.path().join("conversations")).into_iter().map(|saved| saved.model).collect::<Vec<_>>();
  for id in ["chat-model", "pick-section-model"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw(cx);
  }
  // A model's row is a plain element, so it is found through the star inside it and clicked well to the left of that.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let star = gpui_kit::ElementId::from("pick-star-claude/Opus");
    let mut point = window.elements().into_iter().find(|element| element.path().contains(&star)).expect("the model").bounds().center();
    point.x -= gpui_kit::px(80.);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw(cx);
  assert_eq!(models(), [None], "the running turn keeps what it started with");
  // The first Escape closes the card and the second stops the turn.
  cx.simulate_keystrokes(handle, "escape");
  draw(cx);
  assert!(!shows(cx, handle, "pick-section-model"), "the first Escape closes the card");
  assert!(shows(cx, handle, "chat-stop"), "and leaves the turn running");
  cx.simulate_keystrokes(handle, "escape");
  wait_for_the_turn_to_end(cx, handle);
  say(cx, handle, "second");
  wait(cx, "the second message", |_| data.sent().len() == 2);
  assert_eq!(models(), [Some("Opus".to_string())]);
}

/// An assistant that rested long enough is ended, and the next message starts another.
#[gpui_kit::test]
fn an_idle_assistant_is_ended_and_started_again(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  // A short limit, so that the clock has little to move through: the workspace's repeating looks run on the way.
  cx.update(|cx| cx.set_global(ws_ui::warm_sessions::IdleLimit(Duration::from_secs(2 * 60))));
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
  cx.executor().advance_clock(Duration::from_secs(3 * 60));
  draw(cx);
  say(cx, handle, "third");
  wait(cx, "the third message", |_| data.sent().len() == 3);
  assert_eq!(starts(), 2);
}

/// Only a few idle assistants are kept, the oldest going first, while one at work and one that waits for an answer stay.
#[gpui_kit::test]
fn idle_assistants_are_limited_and_busy_ones_are_kept(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  let processes = || fs::read_to_string(data.project().join("pids.log")).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
  let alive = |id: &String| std::process::Command::new("kill").args(["-0", id]).output().is_ok_and(|output| output.status.success());
  // The two oldest conversations are busy, and more than the limit come to rest after them.
  let busy = ["hold", "permit"];
  let idle = ws_ui::warm_sessions::WARM_LIMIT + 2;
  let messages = busy.iter().map(|message| message.to_string()).chain((0..idle).map(|at| format!("turn {at}")));
  for (at, message) in messages.enumerate() {
    if at > 0 {
      cx.dispatch_action(handle, ws_ui::NewThread);
      draw(cx);
    }
    say(cx, handle, &message);
    wait(cx, "the message", |_| data.sent().len() == at + 1);
    if at >= busy.len() {
      wait_for_the_turn_to_end(cx, handle);
    }
  }
  let started = processes();
  assert_eq!(started.len(), busy.len() + idle);
  wait(cx, "the oldest idle assistants to end", |_| started.iter().filter(|id| alive(id)).count() == busy.len() + idle - 2);
  assert!(started[..busy.len()].iter().all(alive), "work is not interrupted");
  assert!(started[busy.len()..busy.len() + 2].iter().all(|id| !alive(id)), "the least recently used go first");
}

/// A turn that ends in an error keeps the queue back, and the user sends it.
#[gpui_kit::test]
fn a_queued_message_is_kept_after_a_failed_turn(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "fail");
  say(cx, handle, "second");
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-send-held"));
  assert_eq!(data.sent(), ["fail"]);
  cx.update_window(handle, |_, window, cx| window.click(("chat-send-held", 0_usize), cx)).unwrap();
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
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-send-held"));
  cx.update_window(handle, |_, window, cx| window.click(("chat-unqueue", 0_usize), cx)).unwrap();
  draw(cx);
  assert!(!shows(cx, handle, "chat-send-held"));
  assert_eq!(data.sent(), ["hold"]);
}

/// The title the one saved conversation has.
fn saved_title(data: &Scratch) -> String {
  let saved = ws_conversation::load_all(&data.dir.path().join("conversations"));
  saved.first().map(|conversation| conversation.title.clone()).unwrap_or_default()
}

/// A new conversation asks the assistant for its turn only: the first line names it, without a request of its own.
#[gpui_kit::test]
fn a_new_conversation_is_named_without_the_assistant(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "fix the build");
  wait_for_the_turn_to_end(cx, handle);
  assert!(!data.project().join("titles.log").exists());
  wait(cx, "the conversation to be saved", |_| saved_title(&data) == "fix the build");
}

/// Who turns it on has the assistant name the conversation.
#[gpui_kit::test]
fn the_assistant_names_a_conversation_when_asked_to(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_set(cx, "claude", "claude_turns.sh", |preferences| preferences.assistant_titles = true);
  say(cx, handle, "fix the build");
  wait(cx, "the title", |_| saved_title(&data) == "Named by the assistant");
  wait_for_the_turn_to_end(cx, handle);
}

/// How many titles the stand-in was asked for.
fn titles_asked(data: &Scratch) -> usize {
  fs::read_to_string(data.project().join("titles.log")).unwrap_or_default().lines().count()
}

/// Right clicks the card of the one conversation and chooses the fourth entry of its menu, which names it while that is offered.
fn choose_in_the_thread_menu(cx: &mut TestAppContext, handle: AnyWindowHandle) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"));
    let middle = card.expect("the card of the conversation").bounds().center();
    window.pointer_down(middle, gpui_kit::MouseButton::Right, cx);
    window.pointer_up(middle, gpui_kit::MouseButton::Right, cx);
  })
  .unwrap();
  draw(cx);
  for key in ["down", "down", "down", "down", "enter"] {
    cx.simulate_keystrokes(handle, key);
    draw(cx);
  }
}

/// A title can be asked for in the menu of a conversation, which no longer offers it once the conversation has one.
#[gpui_kit::test]
fn a_title_can_be_asked_for_in_the_thread_menu(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  say(cx, handle, "fix the build");
  wait_for_the_turn_to_end(cx, handle);
  assert_eq!(titles_asked(&data), 0);
  choose_in_the_thread_menu(cx, handle);
  wait(cx, "the title", |_| saved_title(&data) == "Named by the assistant");
  // The fourth entry is another one now.
  choose_in_the_thread_menu(cx, handle);
  assert_eq!(titles_asked(&data), 1);
}

/// The lines the slow app server was given that call `method`.
fn called(data: &Scratch, method: &str) -> Vec<String> {
  let received = fs::read_to_string(data.project().join("received")).unwrap_or_default();
  received.lines().filter(|line| line.contains(&format!("\"method\":\"{method}\""))).map(str::to_string).collect()
}

/// A message stopped while the assistant still opens its session never reaches it, also once the session is there.
#[gpui_kit::test]
fn a_message_stopped_before_the_session_opens_is_never_sent(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  say(cx, handle, "first");
  wait(cx, "the session to be asked for", |_| !called(&data, "thread/start").is_empty());
  cx.simulate_keystrokes(handle, "escape");
  draw(cx);
  assert!(!shows(cx, handle, "chat-stop"));
  fs::write(data.project().join("begin"), "").unwrap();
  fs::write(data.project().join("open"), "").unwrap();
  wait(cx, "the session to open", |_| data.project().join("opened").exists());
  // The next message is the first one the assistant is given.
  say(cx, handle, "second");
  wait(cx, "the next message", |_| !called(&data, "turn/start").is_empty());
  let turns = called(&data, "turn/start");
  assert_eq!(turns.len(), 1, "{turns:?}");
  assert!(turns[0].contains("second") && !turns[0].contains("first"), "{turns:?}");
}

/// A stop pressed before the assistant has named the turn is sent as soon as it has.
#[gpui_kit::test]
fn a_stop_before_the_turn_has_a_name_follows_it(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  fs::write(data.project().join("open"), "").unwrap();
  say(cx, handle, "first");
  wait(cx, "the message to be sent", |_| !called(&data, "turn/start").is_empty());
  cx.simulate_keystrokes(handle, "escape");
  draw(cx);
  assert!(called(&data, "turn/interrupt").is_empty());
  fs::write(data.project().join("begin"), "").unwrap();
  wait(cx, "the turn to be interrupted", |_| !called(&data, "turn/interrupt").is_empty());
  let interrupts = called(&data, "turn/interrupt");
  assert!(interrupts[0].contains("\"turnId\":\"tu1\""), "{interrupts:?}");
  wait_for_the_turn_to_end(cx, handle);
}

/// Stopping after the files were saved, while the session is still being opened, sends nothing at all.
#[gpui_kit::test]
fn a_stop_after_the_checkpoint_sends_no_turn(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  git(&data.project(), &["init", "--quiet"]);
  say(cx, handle, "first");
  wait(cx, "the checkpoint", |_| !git(&data.project(), &["for-each-ref", "refs/"]).is_empty());
  settle(cx);
  wait(cx, "the session to be asked for", |_| !called(&data, "thread/start").is_empty());
  cx.simulate_keystrokes(handle, "escape");
  draw(cx);
  fs::write(data.project().join("begin"), "").unwrap();
  fs::write(data.project().join("open"), "").unwrap();
  wait(cx, "the session to open", |_| data.project().join("opened").exists());
  settle(cx);
  assert!(called(&data, "turn/start").is_empty());
}

/// A message whose assistant ended before opening its session is not delivered along with a later one.
#[gpui_kit::test]
fn a_message_is_not_sent_late_after_the_assistant_ended_unready(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  fs::write(data.project().join("die"), "").unwrap();
  fs::write(data.project().join("begin"), "").unwrap();
  say(cx, handle, "first");
  wait(cx, "the session to be asked for", |_| !called(&data, "thread/start").is_empty());
  fs::write(data.project().join("open"), "").unwrap();
  wait_for_the_turn_to_end(cx, handle);
  say(cx, handle, "second");
  wait(cx, "the next message", |_| !called(&data, "turn/start").is_empty());
  settle(cx);
  let turns = called(&data, "turn/start");
  assert_eq!(turns.len(), 1, "{turns:?}");
  assert!(turns[0].contains("second") && !turns[0].contains("first"), "{turns:?}");
}

/// Has the stand-in take a turn and end without answering it.
fn lose_a_turn(cx: &mut TestAppContext, data: &Scratch, handle: AnyWindowHandle, message: &str) {
  for file in ["open", "begin", "lose"] {
    fs::write(data.project().join(file), "").unwrap();
  }
  say(cx, handle, message);
  wait(cx, "the turn to be given", |_| !called(data, "turn/start").is_empty());
}

/// Presses the button with this id.
fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(id, cx);
  })
  .unwrap();
  draw(cx);
}

/// What the saved conversation says of the message on its way.
fn submission(data: &Scratch) -> Option<ws_conversation::Submission> {
  ws_conversation::load_all(&data.dir.path().join("conversations")).into_iter().find_map(|conversation| conversation.submission)
}

/// A turn whose acceptance is never confirmed is not sent again, and what is queued behind it waits for the user.
#[gpui_kit::test]
fn a_turn_without_an_answer_is_never_sent_again_by_itself(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  lose_a_turn(cx, &data, handle, "first");
  // A second press finds the box empty.
  cx.simulate_keystrokes(handle, "enter");
  draw(cx);
  say(cx, handle, "second");
  fs::write(data.project().join("drop"), "").unwrap();
  wait(cx, "the choice about the message", |cx| shows(cx, handle, "chat-submission-again"));
  settle(cx);
  assert_eq!(called(&data, "turn/start").len(), 1);
  assert!(shows(cx, handle, "chat-send-held"));
  // It is kept for a later run of the app as unconfirmed.
  wait(cx, "the state to be saved", |_| {
    submission(&data).is_some_and(|kept| kept.text == "first" && kept.state == ws_conversation::SubmissionState::Uncertain)
  });
  // Only the user's own choice starts another turn, and it carries the follow-up alone.
  cx.update_window(handle, |_, window, cx| window.click(("chat-send-held", 0_usize), cx)).unwrap();
  wait(cx, "the held message", |_| called(&data, "turn/start").len() == 2);
  let turns = called(&data, "turn/start");
  assert!(turns[1].contains("second") && !turns[1].contains("first"), "{turns:?}");
}

/// Sending an unconfirmed message again asks the history first and sends it once when the assistant does not have it.
#[gpui_kit::test]
fn a_message_the_assistant_lacks_is_sent_again_on_request(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  lose_a_turn(cx, &data, handle, "first");
  fs::write(data.project().join("drop"), "").unwrap();
  wait(cx, "the choice about the message", |cx| shows(cx, handle, "chat-submission-again"));
  press(cx, handle, "chat-submission-again");
  wait(cx, "the message to go again", |_| called(&data, "turn/start").len() == 2);
  settle(cx);
  assert_eq!(called(&data, "thread/turns/list").len(), 1);
  assert_eq!(called(&data, "turn/start").len(), 2);
  assert!(!shows(cx, handle, "chat-submission-again"));
}

/// A message the history shows the assistant to have is not sent a second time.
#[gpui_kit::test]
fn a_message_the_assistant_has_is_not_sent_again(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  fs::write(data.project().join("kept"), "").unwrap();
  lose_a_turn(cx, &data, handle, "first");
  fs::write(data.project().join("drop"), "").unwrap();
  wait(cx, "the choice about the message", |cx| shows(cx, handle, "chat-submission-again"));
  press(cx, handle, "chat-submission-again");
  wait(cx, "the history to be asked for", |_| !called(&data, "thread/turns/list").is_empty());
  wait_for_the_turn_to_end(cx, handle);
  settle(cx);
  assert_eq!(called(&data, "turn/start").len(), 1);
  assert!(!shows(cx, handle, "chat-submission-again"));
  wait(cx, "the question to be settled", |_| submission(&data).is_none());
}

/// An unconfirmed message can be left as it is.
#[gpui_kit::test]
fn an_unconfirmed_message_can_be_dismissed(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  lose_a_turn(cx, &data, handle, "first");
  fs::write(data.project().join("drop"), "").unwrap();
  wait(cx, "the choice about the message", |cx| shows(cx, handle, "chat-submission-again"));
  press(cx, handle, "chat-submission-dismiss");
  assert!(!shows(cx, handle, "chat-submission-again"));
  wait(cx, "the choice to be saved", |_| submission(&data).is_none());
  assert_eq!(called(&data, "turn/start").len(), 1);
}

/// A turn the assistant reports as interrupted did not complete, so the queue waits.
#[gpui_kit::test]
fn an_interrupted_turn_holds_the_queue(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation_with(cx, "codex", "codex_slow_start.sh");
  for file in ["open", "begin"] {
    fs::write(data.project().join(file), "").unwrap();
  }
  say(cx, handle, "cutoff");
  wait(cx, "the turn to be given", |_| !called(&data, "turn/start").is_empty());
  say(cx, handle, "second");
  fs::write(data.project().join("cut"), "").unwrap();
  wait_for_the_turn_to_end(cx, handle);
  settle(cx);
  assert!(shows(cx, handle, "chat-send-held"));
  assert_eq!(called(&data, "turn/start").len(), 1);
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
  wait(cx, "the message to be kept", |cx| shows(cx, handle, "chat-send-held"));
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
  let told = |item: &ws_conversation::Item| matches!(item, ws_conversation::Item::Notice { text, .. } if text.starts_with("Could not start"));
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
  // Where the tall reply stands says how far the list is scrolled.
  let top = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.find("chat-reply-1-menu").bounds().top()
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

/// The words of a sent message can be dragged over and copied, though the message box keeps the keyboard.
#[gpui_kit::test]
fn the_words_of_a_sent_message_can_be_selected_and_copied(cx: &mut TestAppContext) {
  let (_data, handle) = open_conversation(cx);
  say(cx, handle, "pick these words");
  wait_for_the_turn_to_end(cx, handle);
  // As when writing: the keyboard is in the message box.
  cx.update_window(handle, |_, window, cx| window.click("message-box", cx)).unwrap();
  draw(cx);
  // The bubble stands right above the buttons of the message and ends where they end.
  let (from, to) = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let copy = window.find("chat-copy-0").bounds();
      let height = copy.origin.y - gpui_kit::px(24.);
      (gpui_kit::point(copy.origin.x + gpui_kit::px(68.), height), gpui_kit::point(copy.origin.x - gpui_kit::px(300.), height))
    })
    .unwrap();
  let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
  visual.simulate_mouse_down(from, gpui_kit::MouseButton::Left, gpui_kit::Modifiers::default());
  visual.simulate_mouse_move(to, Some(gpui_kit::MouseButton::Left), gpui_kit::Modifiers::default());
  visual.simulate_mouse_up(to, gpui_kit::MouseButton::Left, gpui_kit::Modifiers::default());
  draw(cx);
  cx.simulate_keystrokes(handle, "secondary-c");
  draw(cx);
  assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("pick these words"));
}

/// The right click menu of a sent message selects and copies all of it.
#[gpui_kit::test]
fn the_menu_of_a_sent_message_selects_and_copies_it(cx: &mut TestAppContext) {
  let (_data, handle) = open_conversation(cx);
  say(cx, handle, "take all of this");
  wait_for_the_turn_to_end(cx, handle);
  // The rows are reached by the keyboard: *Select All* is the last one, *Copy* the first that can be chosen.
  let choose = |cx: &mut TestAppContext, key: &str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let middle = window.find("chat-message-bubble-0").bounds().center();
      window.pointer_down(middle, gpui_kit::MouseButton::Right, cx);
      window.pointer_up(middle, gpui_kit::MouseButton::Right, cx);
    })
    .unwrap();
    draw(cx);
    for key in [key, "enter"] {
      cx.simulate_keystrokes(handle, key);
      draw(cx);
    }
  };
  let copied = |cx: &mut TestAppContext| cx.read_from_clipboard().and_then(|item| item.text());

  choose(cx, "up");
  cx.simulate_keystrokes(handle, "secondary-c");
  draw(cx);
  assert_eq!(copied(cx).as_deref(), Some("take all of this"), "the copy key takes a message selected whole");

  cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
  choose(cx, "down");
  assert_eq!(copied(cx).as_deref(), Some("take all of this"), "so does the menu");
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
    // A finished turn is committed, so a message is needed, which must not come from whatever the machine has set up.
    commit_service::use_stand_in();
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

/// Whether an element with this id is drawn in the conversation.
fn has(desk: &Desk, id: &'static str, cx: &mut TestAppContext) -> bool {
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    window.try_find(id).is_some()
  })
  .unwrap()
}

/// A sent message is changed where it stands, and Enter sends the new words as another message.
#[gpui_kit::test]
fn an_edited_message_is_sent_again_from_its_place(cx: &mut TestAppContext) {
  let mut desk = Desk::new(&stand_in());
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::NewThread);
  draw(cx);
  desk.say("original", cx);
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  cx.update_window(desk.handle(), |_, window, cx| window.click("chat-edit-0", cx)).unwrap();
  draw(cx);
  assert!(has(&desk, "chat-editing", cx));
  desk.say(" changed", cx);
  // The stand-in notes the text alone right after the whole line, so that is what is waited for.
  let noted = desk.project.join("sent.log");
  wait(cx, "the changed message", |_| fs::read_to_string(&noted).is_ok_and(|sent| sent.lines().count() == 2));
  let sent = fs::read_to_string(&noted).unwrap();
  assert!(sent.lines().last().is_some_and(|line| line.contains("original") && line.contains("changed")), "{sent}");
  assert!(!has(&desk, "chat-editing", cx));
}

/// While a tool runs, the end of the work says what it is for.
#[gpui_kit::test]
fn a_running_tool_has_a_line_of_its_own(cx: &mut TestAppContext) {
  let mut desk = Desk::new(&stand_in());
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::NewThread);
  draw(cx);
  desk.say("describe", cx);
  wait(cx, "the running tool", |cx| has(&desk, "chat-running", cx));
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  assert!(!has(&desk, "chat-running", cx));
}

/// Work left in the background stays on the box after its turn, and the turn the assistant then begins by itself can be stopped.
#[gpui_kit::test]
fn background_work_shows_until_it_ends(cx: &mut TestAppContext) {
  let mut desk = Desk::new(&stand_in());
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::NewThread);
  draw(cx);
  desk.say("behind", cx);
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  assert!(has(&desk, "chat-background-b1", cx));
  assert!(!has(&desk, "chat-stop", cx));
  // The turn is over, but the list still counts the conversation as working.
  assert!(has(&desk, "session-working", cx));
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the turn the assistant begins", |cx| has(&desk, "chat-stop", cx));
  assert!(!has(&desk, "chat-background-b1", cx));
  fs::write(desk.project.join("done"), "").unwrap();
  wait(cx, "the end of that turn", |cx| !has(&desk, "chat-stop", cx));
  assert!(!has(&desk, "session-working", cx));
  assert!(desk.transcript_has("the build is uploaded"));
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

/// Where the long reply stands, which says how far the list is scrolled; zero before it arrived. It is the only reply until the
/// turn ends, when it folds into the work and the answer, as tall, takes its place.
fn reply_top(desk: &Desk, cx: &mut TestAppContext) -> gpui_kit::Pixels {
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    let reply = window.try_find("chat-reply-2-menu").or_else(|| window.try_find("chat-reply-1-menu"));
    reply.map_or(gpui_kit::Pixels::ZERO, |reply| reply.bounds().origin.y)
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
  wait(cx, "a reply longer than the window", |cx| reply_top(&desk, cx) < gpui_kit::Pixels::ZERO);
  let at_end = reply_top(&desk, cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    use gpui_kit::InputEvent as _;

    window.render_frame(cx);
    // Above the message box, where only the messages are.
    let below = window.find("message-box").bounds();
    let position = gpui_kit::point(below.center().x, below.origin.y - gpui_kit::px(100.));
    window.pointer_move(position, None, cx);
    let up = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::Pixels::ZERO, gpui_kit::px(10.)));
    window.dispatch_event(gpui_kit::ScrollEvent { position, delta: up, ..Default::default() }.to_platform_input(), cx);
    window.render_frame(cx);
  })
  .unwrap();
  draw(cx);
  let read = reply_top(&desk, cx);
  assert!(read > at_end, "the list moved toward its start");
  fs::write(desk.project.join("go"), "").unwrap();
  wait(cx, "the end of the turn", |_| desk.transcript_has("Worked"));
  settle(cx);
  assert_eq!(reply_top(&desk, cx), read);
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
  fs::write(desk.project.join(".gitignore"), "received\ndeafen\ndeaf\nsent.log\nstarts.log\n").unwrap();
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

/// Opens a window on a saved conversation whose change still waits, from its card in the thread column.
fn open_with_claimed_change(desk: &mut Desk, assistant: &str, cx: &mut TestAppContext) {
  let mut conversation = ws_conversation::Conversation::new(desk.project.clone(), desk.project.clone(), assistant);
  // Only a conversation with something said is listed.
  conversation.said("earlier");
  conversation.apply(ws_conversation::Event::Finished { milliseconds: 1, window: None, error: None, cost: None });
  conversation.touch(vec![desk.project.join("a.txt")]);
  // The user asked for a branch; without one nothing is committed.
  (conversation.branch_name, conversation.branch_named) = (Some("work".into()), true);
  ws_conversation::save(&desk.data.path().join("conversations"), &conversation).unwrap();
  desk.open(cx);
  cx.dispatch_action(desk.handle(), ws_ui::ShowFullTerminal);
  draw(cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw(cx);
  cx.update_window(desk.handle(), |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"));
    let point = card.expect("the card of the conversation").bounds().center();
    click_at(window, point, cx);
  })
  .unwrap();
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

/// A code block of a reply names its language and copies exactly its code.
#[gpui_kit::test]
fn a_code_block_of_a_reply_can_be_copied(cx: &mut TestAppContext) {
  let (_data, handle) = open_conversation(cx);
  say(cx, handle, "snippet");
  wait_for_the_turn_to_end(cx, handle);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("copy-code", cx);
  })
  .unwrap();
  draw(cx);
  assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("env | grep TOKEN"));
}

/// Naming several long conversations asks first, keeping the message in its box, and what was added is shown under the message.
#[gpui_kit::test]
fn a_large_addition_is_asked_about_and_then_shown(cx: &mut TestAppContext) {
  let (data, handle) = open_conversation(cx);
  let store = data.dir.path().join("conversations");
  let ids: Vec<String> = (0..2)
    .map(|_| {
      let mut other = ws_conversation::Conversation::new(data.project(), data.project(), "claude");
      other.said(&"z".repeat(40_000));
      ws_conversation::save(&store, &other).expect("save");
      other.id
    })
    .collect();
  let received = || fs::read_to_string(data.project().join("received")).unwrap_or_default();

  say(cx, handle, "first");
  wait(cx, "the first message", |_| data.sent().len() == 1);
  wait_for_the_turn_to_end(cx, handle);
  say(cx, handle, &format!("compare {} {}", ids[0], ids[1]));
  assert_eq!(data.sent().len(), 1, "nothing leaves before the user agrees");

  // Enter answers the question with its main button.
  cx.simulate_keystrokes(handle, "enter");
  wait(cx, "the message with the threads", |_| data.sent().len() == 2);
  assert_eq!(received().matches("<referenced-thread").count(), 2);
  wait(cx, "what was added", |cx| shows(cx, handle, "chat-added-"));
}
