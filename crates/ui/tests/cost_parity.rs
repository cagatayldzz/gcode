//! The gate on what a conversation costs: with the settings of a first start, the app gives the assistant program exactly the
//! messages the user sent, once, and adds only what is listed here to what the program would get on its own. A change that adds a
//! model request or context fails here; see `docs/cost-parity.md`.

// The window, the recorder and the record of its runs.
#[path = "common/parity.rs"]
mod parity;

use gpui_kit::TestAppContext;
use parity::{Desk, Run};
use serde_json::Value;
use std::{fs, time::Duration};
use ws_conversation::provider;

/// How long a stand-in is waited for.
const PATIENCE: Duration = Duration::from_secs(30);

/// A window on a conversation with the stand-in for Claude Code.
fn claude(cx: &mut TestAppContext) -> Desk {
  Desk::open(cx, "claude", &parity::fixture("claude_parity.sh"), &[])
}

/// Whether a run is a conversation's process, which is the only kind that may be given messages.
fn converses(run: &Run) -> bool {
  run.arguments.iter().any(|argument| argument == "--include-partial-messages")
}

/// Sends a message and waits for its answer.
fn turn(desk: &Desk, cx: &mut TestAppContext, message: &str) {
  desk.say(cx, message);
  wait_for(desk, cx, message);
}

/// Waits until the program has the message and the turn is over.
fn wait_for(desk: &Desk, cx: &mut TestAppContext, message: &str) {
  parity::wait(cx, "the message to arrive", PATIENCE, |_| desk.messages().iter().any(|sent| sent == message));
  parity::wait_for_the_turn_to_end(cx, desk.handle, PATIENCE);
}

/// Lets the timers of the app run, so that whatever it does by itself has happened.
fn pass_time(cx: &mut TestAppContext, minutes: u64) {
  cx.executor().advance_clock(Duration::from_secs(minutes * 60));
  // What a timer started runs as a program of its own, outside the clock of the test.
  std::thread::sleep(Duration::from_millis(500));
  parity::draw(cx);
}

/// Longer than the app waits between two looks at an account's limits while nothing works.
const PAST_EVERY_TIMER: u64 = 6;

/// Fails on any run that could cost something without a message of the user: it is not a conversation's and is none of the
/// known looks that ask no model.
fn assert_only_known_runs(desk: &Desk) {
  let claude = parity::assistant("claude");
  let usage = provider("claude").unwrap().usage_arguments();
  let catalog = parity::words(&claude["catalog"]["args"]);
  let status = parity::words(&claude["account"]["status"]);
  for run in desk.runs().iter().filter(|run| !converses(run)) {
    let known = run.arguments == usage || run.arguments == catalog || run.arguments == status || run.arguments == ["--version"];
    assert!(known, "a run the gate does not know: {:?}", run.arguments);
    assert!(run.messages().is_empty(), "a run besides the conversation was given a message: {run:?}");
  }
}

/// The options of a conversation's process without what the app adds, after checking that what it adds is what is declared.
fn without_additions(run: &Run) -> Vec<String> {
  let (kept, added) = split(run, &parity::ADDED_OPTIONS);
  assert_eq!(added, [parity::ADDED_INSTRUCTIONS.trim()]);
  assert!(!run.arguments.iter().any(|argument| argument == parity::TOOLS_OPTION), "tool servers nobody turned on: {run:?}");
  kept
}

/// Takes `options` and their values out of a run's arguments: the other arguments, and the values in the order of `options`.
fn split(run: &Run, options: &[&str]) -> (Vec<String>, Vec<String>) {
  let mut words = run.arguments.iter();
  let (mut kept, mut added) = (Vec::new(), Vec::new());
  while let Some(word) = words.next() {
    if options.contains(&word.as_str()) {
      added.push((word.as_str(), words.next().expect("a value").clone()));
    } else {
      kept.push(word.clone());
    }
  }
  assert_eq!(added.iter().map(|(option, _)| *option).collect::<Vec<_>>(), options);
  (kept, added.into_iter().map(|(_, value)| value).collect())
}

/// With the app's tools turned on, their servers are the one further addition.
#[cfg(unix)]
#[gpui_kit::test]
fn turning_the_apps_tools_on_adds_only_their_servers(cx: &mut TestAppContext) {
  let desk = Desk::open_with(cx, "claude", &parity::fixture("claude_parity.sh"), &[], |preferences| preferences.app_tools = true);
  turn(&desk, cx, "fix the build");
  let runs = desk.runs();
  let conversation = runs.iter().find(|run| converses(run)).expect("the conversation");
  let (kept, added) = split(conversation, &[parity::ADDED_OPTIONS[0], parity::TOOLS_OPTION]);
  assert_eq!(kept, parity::words(&parity::assistant("claude")["chat"]));
  let servers: Value = serde_json::from_str(&added[1]).expect("the tool servers");
  let mut names: Vec<&str> = servers["mcpServers"].as_object().expect("the tool servers").keys().map(String::as_str).collect();
  names.sort_unstable();
  // The built-in browser is only there on macOS.
  let mut expected = vec![ws_browser_tools::THREADS_SERVER_NAME];
  if cfg!(target_os = "macos") {
    expected.push(ws_browser_tools::SERVER_NAME);
  }
  expected.sort_unstable();
  assert_eq!(names, expected);
}

/// Several windows that all want the figures of one account start one program to ask, and no question asks a model.
#[cfg(unix)]
#[gpui_kit::test]
fn several_windows_ask_about_an_account_once(cx: &mut TestAppContext) {
  let desk = claude(cx);
  let list = cx.update(|_| {
    let mut list = ws_storage::ProfileList::load(&ws_storage::data_dir());
    let added = [list.add("second"), list.add("third")];
    added.map(|profile| profile.expect("add a profile"))
  });
  for profile in list {
    // A new profile starts with the defaults, which would ask the real program.
    let settings = ws_storage::data_dir().join("preferences.json");
    fs::create_dir_all(profile.dir()).expect("create the profile's folder");
    fs::copy(settings, profile.dir().join("preferences.json")).expect("copy the settings");
    cx.update(|cx| ws_ui::open_window(profile, cx));
    parity::draw(cx);
  }
  assert_eq!(cx.windows().len(), 3);
  pass_time(cx, 1);
  let usage = provider("claude").unwrap().usage_arguments();
  let asked = desk.runs().iter().filter(|run| run.arguments == usage).count();
  assert_eq!(asked, 1);
  assert!(desk.messages().is_empty());
}

/// Short and continuing turns and a long paste: one process, each message given to it once and as written, nothing else asked.
#[cfg(unix)]
#[gpui_kit::test]
fn a_conversation_costs_only_the_turns_that_were_sent(cx: &mut TestAppContext) {
  let desk = claude(cx);
  turn(&desk, cx, "fix the build");
  // About five thousand tokens, just short of what would be sent as a file.
  let long = (1..=400).map(|line| format!("line {line}: the quick brown fox jumps over it")).collect::<Vec<_>>().join("\n");
  desk.paste(cx, &long);
  wait_for(&desk, cx, &long);
  let mut sent = vec!["fix the build".to_string(), long];
  for number in 1..=8 {
    let message = format!("and step {number}");
    turn(&desk, cx, &message);
    sent.push(message);
  }
  pass_time(cx, PAST_EVERY_TIMER);
  sent.sort();
  assert_eq!(desk.messages(), sent);
  let runs = desk.runs();
  let conversations: Vec<&Run> = runs.iter().filter(|run| converses(run)).collect();
  assert_eq!(conversations.len(), 1, "{conversations:?}");
  assert_eq!(without_additions(conversations[0]), parity::words(&parity::assistant("claude")["chat"]));
  assert_only_known_runs(&desk);
}

/// A very long paste is not given to the program as text: the message names a file that holds all of it.
#[cfg(unix)]
#[gpui_kit::test]
fn a_very_long_paste_reaches_the_program_as_a_file(cx: &mut TestAppContext) {
  let desk = claude(cx);
  let long = (1..=2000).map(|line| format!("line {line}: the quick brown fox jumps over it")).collect::<Vec<_>>().join("\n");
  desk.paste(cx, &long);
  parity::wait(cx, "the message to arrive", PATIENCE, |_| !desk.messages().is_empty());
  let sent = desk.messages().remove(0);
  assert!(sent.contains("A pasted text of 2000 lines") && !sent.contains("line 1000:"), "{sent}");
  let file = sent.split('`').nth(1).expect("the file is named");
  assert_eq!(std::fs::read_to_string(file).expect("read the kept paste"), long);
}

/// A session that goes on in another process is resumed by the program: the earlier turns are not given to it again.
#[cfg(unix)]
#[gpui_kit::test]
fn a_resumed_session_is_not_replayed(cx: &mut TestAppContext) {
  let desk = claude(cx);
  cx.update(|cx| cx.set_global(ws_ui::warm_sessions::IdleLimit(Duration::from_secs(60))));
  turn(&desk, cx, "first");
  pass_time(cx, 2);
  turn(&desk, cx, "second");
  let runs = desk.runs();
  let resumed: Vec<&Run> = runs.iter().filter(|run| run.arguments.iter().any(|argument| argument == "--resume")).collect();
  assert_eq!(resumed.len(), 1, "{runs:?}");
  assert_eq!(resumed[0].messages(), ["second"]);
  let mut expected = parity::words(&parity::assistant("claude")["chat"]);
  expected.extend(["--resume".to_string(), "s1".to_string()]);
  assert_eq!(without_additions(resumed[0]), expected);
  assert_eq!(desk.messages(), ["first", "second"]);
  assert_only_known_runs(&desk);
}

/// A stopped turn is not tried again, by itself or with the next message.
#[cfg(unix)]
#[gpui_kit::test]
fn a_cancelled_turn_is_never_submitted_again(cx: &mut TestAppContext) {
  let desk = claude(cx);
  desk.say(cx, "hold");
  parity::wait(cx, "the message to arrive", PATIENCE, |_| desk.messages() == ["hold"]);
  cx.simulate_keystrokes(desk.handle, "escape");
  parity::wait_for_the_turn_to_end(cx, desk.handle, PATIENCE);
  pass_time(cx, PAST_EVERY_TIMER);
  assert_eq!(desk.messages(), ["hold"]);
  turn(&desk, cx, "something else");
  assert_eq!(desk.messages(), ["hold", "something else"]);
  assert_only_known_runs(&desk);
}

/// A conversation at its limit sends nothing until the user says so, and then once.
#[cfg(unix)]
#[gpui_kit::test]
fn a_message_past_the_limit_waits_for_the_user(cx: &mut TestAppContext) {
  // The stand-in reports eleven tokens for a turn.
  let desk = Desk::open_with(cx, "claude", &parity::fixture("claude_parity.sh"), &[], |preferences| preferences.cap_thread = 15);
  turn(&desk, cx, "first");
  desk.say(cx, "second");
  pass_time(cx, 1);
  assert_eq!(desk.messages(), ["first"], "asked about, not sent");
  // The dialog's confirming button has the keyboard.
  cx.simulate_keystrokes(desk.handle, "enter");
  parity::draw(cx);
  wait_for(&desk, cx, "second");
  assert_eq!(desk.messages(), ["first", "second"]);
}

/// A program that answers `/usage` by calling a model is asked once and never again.
#[cfg(unix)]
#[gpui_kit::test]
fn a_program_that_bills_the_usage_question_is_asked_once(cx: &mut TestAppContext) {
  let desk = Desk::open(cx, "claude", &parity::fixture("claude_parity.sh"), &[("PARITY_BILLS_USAGE", "1".to_string())]);
  for _ in 0..4 {
    pass_time(cx, PAST_EVERY_TIMER);
  }
  std::env::remove_var("PARITY_BILLS_USAGE");
  let usage = provider("claude").unwrap().usage_arguments();
  assert_eq!(desk.runs().iter().filter(|run| run.arguments == usage).count(), 1);
}

/// The limits are asked about at the start and around the turns, never because time has passed.
#[cfg(unix)]
#[gpui_kit::test]
fn the_limits_are_asked_about_at_turns_not_on_a_timer(cx: &mut TestAppContext) {
  let desk = claude(cx);
  let usage = provider("claude").unwrap().usage_arguments();
  let asked = || desk.runs().iter().filter(|run| run.arguments == usage).count();
  pass_time(cx, 1);
  pass_time(cx, PAST_EVERY_TIMER);
  assert_eq!(asked(), 1);
  turn(&desk, cx, "first");
  pass_time(cx, 0);
  let after_the_turn = asked();
  assert!(after_the_turn > 1, "the turn asks again");
  pass_time(cx, PAST_EVERY_TIMER);
  assert_eq!(asked(), after_the_turn);
}

/// A question that gets no answer, as offline or signed out, is repeated ever more rarely.
#[cfg(unix)]
#[gpui_kit::test]
fn an_unanswered_usage_question_is_not_repeated_at_every_look(cx: &mut TestAppContext) {
  let desk = claude(cx);
  for _ in 0..30 {
    pass_time(cx, 1);
  }
  let usage = provider("claude").unwrap().usage_arguments();
  let asked = desk.runs().iter().filter(|run| run.arguments == usage).count();
  assert!((1..=4).contains(&asked), "{asked} questions in half an hour");
  assert!(desk.messages().is_empty());
}

/// Codex is given the typed message once, and its thread only the instructions and trust the app declares.
#[cfg(unix)]
#[gpui_kit::test]
fn a_codex_turn_costs_only_what_was_sent(cx: &mut TestAppContext) {
  let desk = Desk::open(cx, "codex", &parity::fixture("codex_parity.sh"), &[]);
  turn(&desk, cx, "fix the build");
  pass_time(cx, PAST_EVERY_TIMER);
  assert_eq!(desk.messages(), ["fix the build"]);
  let runs = desk.runs();
  let threads: Vec<Value> =
    runs.iter().flat_map(Run::given).filter(|line| line["method"] == "thread/start" || line["method"] == "thread/resume").collect();
  assert_eq!(threads.len(), 1, "{threads:?}");
  let keys = |value: &Value| {
    let mut keys: Vec<String> = value.as_object().into_iter().flatten().map(|(key, _)| key.clone()).collect();
    keys.sort();
    keys
  };
  assert_eq!(keys(&threads[0]["params"]), ["config", "cwd", "developerInstructions"]);
  assert_eq!(keys(&threads[0]["params"]["config"]), ["projects"]);
  assert_eq!(threads[0]["params"]["developerInstructions"], parity::ADDED_INSTRUCTIONS.trim());
  // Only the server and the look at the account's limits and at the models may run, and only the first is given a message.
  let codex = parity::assistant("codex");
  let known = [parity::words(&codex["chat"]), parity::words(&codex["catalog"]["args"]), parity::words(&codex["account"]["status"])];
  for run in &runs {
    assert!(known.contains(&run.arguments) || run.arguments == ["--version"], "a run the gate does not know: {:?}", run.arguments);
  }
  assert_eq!(fs::read_dir(desk.project()).unwrap().count(), 0, "the stand-in writes nothing");
}
