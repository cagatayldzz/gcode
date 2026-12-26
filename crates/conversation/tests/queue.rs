//! The bound on what waits between an assistant and the app: order, the budget, and that nothing hangs when a side goes away.

mod common;

use common::{flood, Seen};
use futures::{executor::block_on, task::noop_waker, Stream as _, StreamExt as _};
use std::{
  pin::Pin,
  sync::mpsc,
  task::{Context, Poll},
  thread,
  time::{Duration, Instant},
};
use ws_conversation::{allow_line, event_queue, user_line, Event, Events, Process, Start, COALESCE_LIMIT, QUEUE_LIMIT};

/// How long anything here may take before it counts as a hang.
const LIMIT: Duration = Duration::from_secs(30);

/// A line that shows one reply of `length` bytes.
fn reply(length: usize, position: u64) -> Event {
  Event::Line(vec![Event::Reply("x".repeat(length))], position)
}

/// Text that waits is joined in order, a line without events adds its position only, and nothing else is joined.
#[test]
fn waiting_text_is_joined_without_changing_the_order() {
  let (sender, events) = event_queue(QUEUE_LIMIT);
  let delta = |text: &str| Event::Delta(text.into());
  let thought = |text: &str| Event::Pondering(text.into());
  for event in [
    Event::Line(Vec::new(), 1),
    Event::Line(vec![delta("a")], 2),
    Event::Line(vec![delta("b")], 3),
    Event::Line(Vec::new(), 4),
    Event::Line(vec![thought("c")], 5),
    Event::Line(vec![thought("d")], 6),
    Event::Line(vec![delta("e")], 7),
    Event::Closed(String::new()),
  ] {
    assert!(sender.send(event));
  }
  drop(sender);
  assert_eq!(
    block_on(events.collect::<Vec<_>>()),
    [Event::Line(vec![delta("ab")], 4), Event::Line(vec![thought("cd")], 6), Event::Line(vec![delta("e")], 7), Event::Closed(String::new()),]
  );
}

/// A burst of text is joined in pieces of a bounded length, and stays within the budget.
#[test]
fn joined_text_has_a_longest_length() {
  let (sender, mut events) = event_queue(QUEUE_LIMIT);
  for at in 0..1000 {
    assert!(sender.send(Event::Line(vec![Event::Delta("x".repeat(1000))], at)));
  }
  drop(sender);
  assert!(events.peak_bytes() < QUEUE_LIMIT);
  let mut total = 0;
  while let Some(Event::Line(line, _)) = block_on(events.next()) {
    let [Event::Delta(text)] = line.as_slice() else { panic!("something else than text") };
    assert!(text.len() <= COALESCE_LIMIT);
    total += text.len();
  }
  assert_eq!(total, 1_000_000);
}

/// A full queue holds the sender back, an event larger than the budget gets in alone, and a consumer that goes releases the sender.
#[test]
fn a_full_queue_holds_the_sender_back_until_the_consumer_goes() {
  let (sender, mut events) = event_queue(10_000);
  let (sent, progress) = mpsc::channel();
  let producer = thread::spawn(move || {
    for (at, length) in [50_000, 8_000, 8_000].into_iter().enumerate() {
      let taken = sender.send(reply(length, at as u64));
      sent.send(taken).unwrap();
    }
  });
  assert_eq!(progress.recv_timeout(LIMIT), Ok(true), "the oversized event is let in");
  assert!(progress.recv_timeout(Duration::from_millis(100)).is_err(), "nothing fits beside it");
  assert!(events.queued_bytes() >= 50_000);
  assert_eq!(block_on(events.next()), Some(reply(50_000, 0)));
  assert_eq!(progress.recv_timeout(LIMIT), Ok(true));
  assert!(progress.recv_timeout(Duration::from_millis(100)).is_err(), "the third waits for room");
  drop(events);
  assert_eq!(progress.recv_timeout(LIMIT), Ok(false));
  producer.join().unwrap();
}

/// A consumer that is behind lets its thread go now and then, and is woken at once.
#[test]
fn a_consumer_that_is_behind_still_yields() {
  let (sender, mut events) = event_queue(QUEUE_LIMIT);
  for at in 0..100 {
    assert!(sender.send(reply(1, at)));
  }
  let waker = noop_waker();
  let mut context = Context::from_waker(&waker);
  let mut taken = 0;
  while let Poll::Ready(Some(_)) = Pin::new(&mut events).poll_next(&mut context) {
    taken += 1;
  }
  assert!(taken < 100, "everything was handed over in one go");
  assert!(matches!(Pin::new(&mut events).poll_next(&mut context), Poll::Ready(Some(_))));
}

/// Waits until the queue holds half of what it may.
fn wait_until_half_full(events: &Events) {
  let since = Instant::now();
  while events.queued_bytes() < QUEUE_LIMIT / 2 {
    assert!(since.elapsed() < LIMIT, "nothing arrived");
    thread::sleep(Duration::from_millis(5));
  }
}

/// The stand-in as a child of this process.
fn start(folder: &std::path::Path) -> Start {
  Start { program: flood(), folder: folder.into(), environment: Vec::new(), relay: None, protocol: &ws_conversation::StreamJsonProtocol }
}

/// A consumer slower than the assistant gets everything in order, with no more than the budget waiting.
#[test]
fn a_slow_consumer_of_a_child_gets_everything_within_the_budget() {
  let folder = tempfile::tempdir().unwrap();
  let (mut process, mut events) = Process::start(&start(folder.path())).unwrap();
  process.send(&user_line("go")).unwrap();
  // Reading starts only once the program is well ahead, however loaded the computer is.
  wait_until_half_full(&events);
  let mut seen = Seen::default();
  block_on(async {
    while let Some(event) = events.next().await {
      // Slower than the program writes, for long enough that the queue fills.
      thread::sleep(Duration::from_micros(200));
      let Event::Line(line, _) = event else { break };
      seen.take(&line);
      if let Some(Event::Permission(request)) = line.first() {
        process.send(&allow_line(request)).unwrap();
      }
    }
  });
  assert!(seen.asked && seen.finished);
  println!("child, slow consumer: peak {} bytes queued", events.peak_bytes());
  assert!(events.peak_bytes() > QUEUE_LIMIT / 2, "the queue never filled, so nothing was tested");
  assert!(events.peak_bytes() <= QUEUE_LIMIT);
}

/// With nobody reading, writing to the assistant does not wait for it, and ending it releases the reading thread.
#[test]
fn a_child_that_is_not_read_can_be_written_to_and_ended() {
  let folder = tempfile::tempdir().unwrap();
  let (mut process, events) = Process::start(&start(folder.path())).unwrap();
  process.send(&user_line("go")).unwrap();
  wait_until_half_full(&events);
  // Far more than a pipe holds, to a program that is stuck writing and reads nothing.
  let writing = Instant::now();
  process.send(&"y".repeat(1_000_000)).unwrap();
  assert!(writing.elapsed() < Duration::from_secs(1), "the writer waited for the program");
  let stopping = Instant::now();
  drop(process);
  // The stream ends only once the reading thread is gone.
  block_on(events.collect::<Vec<_>>());
  println!("child, unread: stopped in {:?}", stopping.elapsed());
  assert!(stopping.elapsed() < Duration::from_secs(5));
}
