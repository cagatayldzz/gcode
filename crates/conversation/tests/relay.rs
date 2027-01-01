//! A turn behind a relay: left by one version of the app and taken over by the next.

mod common;

use common::{flood, Seen};
use futures::{executor::block_on, StreamExt as _};
use std::{
  path::PathBuf,
  thread,
  time::{Duration, Instant},
};
use ws_conversation::{
  allow_line, background_elsewhere, busy_elsewhere, run_relay, set_background, set_busy, user_line, BackgroundTask, Conversation, Event, Events,
  Handoff, Item, Process, Relayed, Start, QUEUE_LIMIT,
};

/// Runs as the relay when started as one, else runs the test.
fn main() {
  if run_relay(std::env::args_os()) {
    return;
  }
  a_turn_is_taken_over_while_it_waits_for_permission();
  println!("test a_turn_is_taken_over_while_it_waits_for_permission ... ok");
  a_flood_is_taken_over_in_the_middle();
  println!("test a_flood_is_taken_over_in_the_middle ... ok");
  an_idle_relay_passes_on_input_half_lines_and_the_last_output();
  println!("test an_idle_relay_passes_on_input_half_lines_and_the_last_output ... ok");
  a_killed_relay_is_noticed();
  println!("test a_killed_relay_is_noticed ... ok");
  a_stopped_relay_ends();
  println!("test a_stopped_relay_ends ... ok");
}

/// Applies the events until `stop` holds, and returns how much of the output they took.
fn follow(events: &mut Events, conversation: &mut Conversation, stop: impl Fn(&Conversation) -> bool) -> u64 {
  let mut position = 0;
  block_on(async {
    while !stop(conversation) {
      let event = events.next().await.expect("the run ended early");
      if let Event::Line(_, at) = &event {
        position = *at;
      }
      conversation.apply(event);
    }
  });
  position
}

/// The first app leaves while the assistant waits; the second one answers it, and nothing is lost or repeated.
fn a_turn_is_taken_over_while_it_waits_for_permission() {
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/assistant.sh");
  let folder = tempfile::tempdir().unwrap();
  let relay = folder.path().join("relay");
  let start = Start {
    program: ("/bin/sh".into(), vec![script.display().to_string()]),
    folder: folder.path().into(),
    environment: Vec::new(),
    relay: Some(Relayed { executable: std::env::current_exe().unwrap(), folder: relay.clone() }),
    protocol: &ws_conversation::StreamJsonProtocol,
  };
  let (mut process, mut events) = Process::start(&start).unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  conversation.said("list the files");
  set_busy(&relay, true);
  process.send(&user_line("list the files")).unwrap();
  let position = follow(&mut events, &mut conversation, |conversation| !conversation.waiting.is_empty());
  assert!(busy_elsewhere(&relay));
  // Work left in the background is told to other apps, also when no turn runs.
  let tasks = vec![BackgroundTask { id: "b1".into(), description: "Run tests".into(), started: 5 }];
  set_background(&relay, &tasks);
  assert_eq!(background_elsewhere(&relay), tasks);
  process.hand_over(Handoff { position, waiting: conversation.waiting.clone(), ..Handoff::default() }).unwrap();
  drop(events);
  assert!(!busy_elsewhere(&relay), "nobody is attached between the two versions");
  assert!(background_elsewhere(&relay).is_empty(), "a list nobody is attached to counts for nothing");

  let (mut process, mut events, handoff) = Process::attach(&relay, &ws_conversation::StreamJsonProtocol).expect("the turn is left to be taken over");
  assert!(Process::attach(&relay, &ws_conversation::StreamJsonProtocol).is_none(), "a turn is taken over once");
  assert_eq!(background_elsewhere(&relay), tasks, "the next version keeps showing it");
  set_background(&relay, &[]);
  assert!(background_elsewhere(&relay).is_empty());
  process.send(&allow_line(&handoff.waiting[0])).unwrap();
  conversation.waiting.clear();
  follow(&mut events, &mut conversation, |conversation| !conversation.working);
  let replies = conversation.items.iter().filter(|item| matches!(item, Item::Reply { .. })).count();
  assert_eq!(replies, 1);
  assert!(matches!(&conversation.items[2], Item::Tool { output: Some(output), .. } if output.is_empty()));
  assert_eq!(conversation.items[3], Item::Worked { milliseconds: 1200 });
  // The assistant ends by itself, and that is told like the end of a child process.
  block_on(async { while !matches!(events.next().await, Some(Event::Closed(_)) | None) {} });
}

/// A consumer that falls behind holds no more than the budget, and a hand over in the middle of the burst loses and repeats
/// nothing: what was still queued is read again from the position of the last line that was taken in.
fn a_flood_is_taken_over_in_the_middle() {
  let folder = tempfile::tempdir().unwrap();
  let relay = folder.path().join("relay");
  let start = Start {
    program: flood(),
    folder: folder.path().into(),
    environment: Vec::new(),
    relay: Some(Relayed { executable: std::env::current_exe().unwrap(), folder: relay.clone() }),
    protocol: &ws_conversation::StreamJsonProtocol,
  };
  let (mut process, mut events) = Process::start(&start).unwrap();
  process.send(&user_line("go")).unwrap();
  let since = Instant::now();
  while events.queued_bytes() < QUEUE_LIMIT / 2 {
    assert!(since.elapsed() < Duration::from_secs(30), "nothing arrived");
    thread::sleep(Duration::from_millis(5));
  }
  let (mut seen, mut position) = (Seen::default(), 0);
  block_on(async {
    while seen.replies < 10 {
      let Some(Event::Line(line, at)) = events.next().await else { panic!("the run ended early") };
      seen.take(&line);
      position = at;
    }
  });
  assert!(events.peak_bytes() <= QUEUE_LIMIT);
  println!("relay, slow consumer: peak {} bytes queued", events.peak_bytes());
  let stopping = Instant::now();
  process.hand_over(Handoff { position, ..Handoff::default() }).unwrap();
  // The reading thread was waiting for room; the stream ends once it is gone.
  block_on(async { while events.next().await.is_some() {} });
  println!("relay, full queue: left in {:?}", stopping.elapsed());
  assert!(stopping.elapsed() < Duration::from_secs(5));

  let (mut process, mut events, _) = Process::attach(&relay, &ws_conversation::StreamJsonProtocol).expect("the turn is left to be taken over");
  block_on(async {
    while !seen.finished {
      let Some(Event::Line(line, _)) = events.next().await else { panic!("the run ended early") };
      seen.take(&line);
      if let Some(Event::Permission(request)) = line.first() {
        process.send(&allow_line(request)).unwrap();
      }
    }
  });
  assert!(seen.asked);
  assert!(events.peak_bytes() <= QUEUE_LIMIT);
}

/// Starts the assistant that writes in halves, and leaves it idle long enough for the waits to reach their longest.
fn start_idle(folder: &tempfile::TempDir) -> (Process, Events) {
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/halves_assistant.sh");
  let start = Start {
    program: ("/bin/sh".into(), vec![script.display().to_string()]),
    folder: folder.path().into(),
    environment: Vec::new(),
    relay: Some(Relayed { executable: std::env::current_exe().unwrap(), folder: folder.path().join("relay") }),
    protocol: &ws_conversation::StreamJsonProtocol,
  };
  let started = Process::start(&start).unwrap();
  thread::sleep(Duration::from_millis(2500));
  started
}

/// The position behind the next line.
fn next_position(events: &mut Events) -> u64 {
  match block_on(events.next()) {
    Some(Event::Line(_, position)) => position,
    _ => panic!("the run ended early"),
  }
}

/// Input reaches an idle assistant, a line is passed on once it is whole, and what was written last comes before the end.
fn an_idle_relay_passes_on_input_half_lines_and_the_last_output() {
  let folder = tempfile::tempdir().unwrap();
  let (mut process, mut events) = start_idle(&folder);
  process.send("go").unwrap();
  let first = "{\"type\":\"first\"}\n".len() as u64;
  assert_eq!(next_position(&mut events), first);
  thread::sleep(Duration::from_millis(2500));
  process.send("end").unwrap();
  assert_eq!(next_position(&mut events), first + "{\"type\":\"last\"}\n".len() as u64);
  assert!(matches!(block_on(events.next()), Some(Event::Closed(said)) if said.is_empty()));
}

/// A relay that is killed leaves no word that it is done, so only the look behind the notifications finds out.
fn a_killed_relay_is_noticed() {
  let folder = tempfile::tempdir().unwrap();
  let (mut process, mut events) = start_idle(&folder);
  process.send("go").unwrap();
  next_position(&mut events);
  let killed = Instant::now();
  process.send("kill").unwrap();
  next_position(&mut events);
  assert!(matches!(block_on(events.next()), Some(Event::Closed(_))));
  assert!(killed.elapsed() < Duration::from_secs(10));
}

/// Dropping the process ends a relay that waits for something to happen.
fn a_stopped_relay_ends() {
  let folder = tempfile::tempdir().unwrap();
  let (process, events) = start_idle(&folder);
  let relay = folder.path().join("relay");
  let run = std::fs::read_dir(&relay).unwrap().flatten().map(|entry| entry.path()).find(|path| path.is_dir()).unwrap();
  drop((process, events));
  let since = Instant::now();
  while !run.join("done").exists() {
    assert!(since.elapsed() < Duration::from_secs(10), "the relay goes on");
    thread::sleep(Duration::from_millis(5));
  }
}
