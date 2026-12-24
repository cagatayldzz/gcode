//! Exercises a debugging session against a stand-in adapter: breakpoints, stepping, variables and how it ends.

use futures::{channel::mpsc::UnboundedReceiver, executor::block_on, StreamExt as _};
use serde_json::json;
use std::path::Path;
use ws_debugger::{Breakpoints, Command, Event, Launch, Session};

/// A launch of the stand-in adapter in the given scenario.
fn launch(folder: &Path, scenario: &str) -> Launch {
  Launch {
    program: env!("CARGO_BIN_EXE_debug-adapter-fixture").into(),
    args: vec![scenario.into()],
    cwd: folder.to_path_buf(),
    adapter_id: "fixture",
    arguments: json!({}),
  }
}

/// The next event that is not program output.
fn next(events: &mut UnboundedReceiver<Event>) -> Event {
  loop {
    match block_on(events.next()).expect("the session reports its end") {
      Event::Output(_) => {}
      event => return event,
    }
  }
}

#[test]
fn a_session_stops_at_a_breakpoint_steps_and_reads_variables() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("lib.rs");
  let mut breakpoints = Breakpoints::default();
  breakpoints.toggle(&file, 4);
  let (session, mut events) = Session::start(&launch(folder.path(), ""), breakpoints).unwrap();

  let Event::Stopped { reason, frames } = next(&mut events) else { panic!("expected a stop") };
  assert_eq!(reason, "breakpoint");
  assert_eq!((frames[0].path.as_deref(), frames[0].line), (Some(file.as_path()), 4));
  assert_eq!(frames[1].path, None);
  let Event::Scopes { frame: 1, scopes } = next(&mut events) else { panic!("expected the scopes of the top frame") };
  assert_eq!(scopes[0].name, "Locals");

  session.send(Command::Expand(scopes[0].reference));
  let Event::Variables { variables, .. } = next(&mut events) else { panic!("expected variables") };
  assert_eq!((variables[0].name.as_str(), variables[0].value.as_str()), ("sum", "3"));
  assert_eq!(variables[1].reference, 11);

  session.send(Command::StepOver);
  assert_eq!(next(&mut events), Event::Running);
  let Event::Stopped { reason, frames } = next(&mut events) else { panic!("expected a stop after the step") };
  assert_eq!((reason.as_str(), frames[0].line), ("step", 5));
  assert!(matches!(next(&mut events), Event::Scopes { .. }));

  session.send(Command::Continue);
  assert_eq!(next(&mut events), Event::Running);
  assert_eq!(next(&mut events), Event::Ended { exit_code: Some(0), error: None });
}

#[test]
fn breakpoints_changed_during_a_session_are_sent_with_lines_counted_from_one() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("lib.rs");
  let mut breakpoints = Breakpoints::default();
  breakpoints.toggle(&file, 0);
  let (session, mut events) = Session::start(&launch(folder.path(), ""), breakpoints.clone()).unwrap();
  let mut output = String::new();
  let mut until = |events: &mut UnboundedReceiver<Event>, expected: &str| {
    while !output.contains(expected) {
      if let Event::Output(text) = block_on(events.next()).unwrap() {
        output.push_str(&text);
      }
    }
  };
  until(&mut events, "breakpoints [1]");
  breakpoints.toggle(&file, 8);
  session.send(Command::SetBreakpoints(breakpoints.clone()));
  until(&mut events, "breakpoints [1, 9]");
  session.send(Command::SetBreakpoints(Breakpoints::default()));
  until(&mut events, "breakpoints []");
}

#[test]
fn stopping_ends_the_session() {
  let folder = tempfile::tempdir().unwrap();
  let (session, mut events) = Session::start(&launch(folder.path(), ""), Breakpoints::default()).unwrap();
  session.send(Command::Stop);
  while !matches!(block_on(events.next()).unwrap(), Event::Ended { error: None, .. }) {}
}

#[test]
fn a_refused_launch_and_a_crashed_adapter_say_why() {
  let folder = tempfile::tempdir().unwrap();
  for (scenario, reason) in [("refuse", "no such program"), ("crash", "adapter could not load")] {
    let (_session, mut events) = Session::start(&launch(folder.path(), scenario), Breakpoints::default()).unwrap();
    let Event::Ended { error: Some(error), .. } = next(&mut events) else { panic!("{scenario}: expected an error") };
    assert!(error.contains(reason), "{scenario}: {error}");
  }
}
