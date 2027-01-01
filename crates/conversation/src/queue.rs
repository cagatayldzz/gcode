//! The events on their way from the thread that reads an assistant to the app that takes them in. What waits is bounded in bytes:
//! a full queue blocks the reading thread, which leaves the rest of the output in the pipe or in the relay's file.
//!
//! - At most [`QUEUE_LIMIT`] bytes wait. An event larger than that is never cut or dropped, since the program may wait for an
//!   answer that repeats it: it is let in alone, into an empty queue.
//! - Outside the queue, the reading thread holds only the line it is passing on.
//! - Order is kept. Text that arrives faster than it is taken is joined, in pieces of at most [`COALESCE_LIMIT`] bytes.

use crate::{Event, Request};
use futures::Stream;
use serde_json::Value;
use std::{
  collections::VecDeque,
  mem::size_of,
  pin::Pin,
  sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Condvar, Mutex, MutexGuard, PoisonError,
  },
  task::{Context, Poll, Waker},
};

/// The most that waits to be taken in, in bytes.
pub const QUEUE_LIMIT: usize = 4 * 1024 * 1024;

/// The longest text that joining makes, so that one piece never holds the consumer up for long.
pub const COALESCE_LIMIT: usize = 64 * 1024;

/// How many events are handed over in a row before the consumer's thread gets to do something else, such as to draw.
const YIELD_AFTER: usize = 64;

/// The most events that ever waited in one queue of this process, for measurements.
static PEAK_EVENTS: AtomicUsize = AtomicUsize::new(0);

/// The most bytes that ever waited in one queue of this process, for measurements.
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

/// The deepest any queue of this process has been, as events and as bytes. The two may come from different queues or moments.
pub fn peak_queue_depth() -> (usize, usize) {
  (PEAK_EVENTS.load(Ordering::Relaxed), PEAK_BYTES.load(Ordering::Relaxed))
}

/// What both ends share.
struct Shared {
  state: Mutex<State>,
  /// Signalled when room was made or nothing more will be taken.
  room: Condvar,
  limit: usize,
}

// The one way to the state.
impl Shared {
  /// The state, also after a thread panicked while it held it: every change of it is complete in itself.
  fn state(&self) -> MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(PoisonError::into_inner)
  }
}

/// What waits, and who is left.
#[derive(Default)]
struct State {
  /// Each event with the bytes it was counted as.
  events: VecDeque<(Event, usize)>,
  bytes: usize,
  /// The most that ever waited.
  peak: usize,
  /// The sending side is gone: the stream ends once it is empty.
  finished: bool,
  /// Nothing more is taken from the sender.
  closed: bool,
  /// The consumer that waits for an event.
  waker: Option<Waker>,
  /// How many events were handed over since the consumer last let its thread go.
  in_a_row: usize,
}

/// A queue that holds at most `limit` bytes, apart from a single event that is larger.
pub fn event_queue(limit: usize) -> (EventSender, Events) {
  let shared = Arc::new(Shared { state: Mutex::default(), room: Condvar::new(), limit });
  (EventSender(shared.clone()), Events(shared))
}

/// The end the reading thread writes to. There is one, and dropping it ends the stream.
pub struct EventSender(Arc<Shared>);

// Sending, and asking whether it is of any use.
impl EventSender {
  /// Adds an event, waiting for room as long as the queue is full. `false` when nobody takes events any more.
  pub fn send(&self, event: Event) -> bool {
    let size = size(&event);
    let mut event = Some(event);
    let mut state = self.0.state();
    loop {
      if state.closed {
        return false;
      }
      // Tried first: joined text takes less room than a new entry.
      event = event.and_then(|event| join(&mut state, event, size, self.0.limit));
      let Some(next) = event.take() else { break };
      // An empty queue takes anything, which is what lets an event larger than the limit through.
      if state.events.is_empty() || state.bytes + size <= self.0.limit {
        state.bytes += size;
        state.events.push_back((next, size));
        break;
      }
      event = Some(next);
      state = self.0.room.wait(state).unwrap_or_else(PoisonError::into_inner);
    }
    state.peak = state.peak.max(state.bytes);
    // Kept beside the queue's own figure, as a measurement cannot reach the queues the app holds.
    PEAK_EVENTS.fetch_max(state.events.len(), Ordering::Relaxed);
    PEAK_BYTES.fetch_max(state.bytes, Ordering::Relaxed);
    let waker = state.waker.take();
    // Woken without the lock, so that the consumer does not run straight into it.
    drop(state);
    if let Some(waker) = waker {
      waker.wake();
    }
    true
  }

  /// Whether nobody takes events any more.
  pub fn is_closed(&self) -> bool {
    self.0.state().closed
  }

  /// A second hold on the queue, for the threads that do not read the assistant.
  pub(crate) fn handle(&self) -> Handle {
    Handle(self.0.clone())
  }
}

// The stream ends with the sender.
impl Drop for EventSender {
  /// Wakes the consumer, which takes what is left and then learns that nothing follows.
  fn drop(&mut self) {
    let mut state = self.0.state();
    state.finished = true;
    let waker = state.waker.take();
    drop(state);
    if let Some(waker) = waker {
      waker.wake();
    }
  }
}

/// Reaches the queue from beside the reading thread.
pub(crate) struct Handle(Arc<Shared>);

// What can be done from there.
impl Handle {
  /// The bytes that wait now, for whoever holds no [`Events`].
  pub(crate) fn queued_bytes(&self) -> usize {
    self.0.state().bytes
  }

  /// Adds a small event about the process itself. It never waits for room, as the one who reports it must not be held.
  pub(crate) fn report(&self, event: Event) {
    let mut state = self.0.state();
    if state.closed {
      return;
    }
    let size = size(&event);
    state.bytes += size;
    state.events.push_back((event, size));
    let waker = state.waker.take();
    drop(state);
    if let Some(waker) = waker {
      waker.wake();
    }
  }

  /// Refuses everything from now on, and releases a sender that waits for room.
  pub(crate) fn close(&self) {
    self.0.state().closed = true;
    self.0.room.notify_all();
  }
}

/// The events of one assistant, in the order it reported them. Dropping it stops the reading thread.
pub struct Events(Arc<Shared>);

// What can be measured from outside.
impl Events {
  /// The bytes that wait now.
  pub fn queued_bytes(&self) -> usize {
    self.0.state().bytes
  }

  /// The most bytes that ever waited.
  pub fn peak_bytes(&self) -> usize {
    self.0.state().peak
  }
}

// Read by one task.
impl Stream for Events {
  type Item = Event;

  /// Hands over the oldest event, and now and then lets the thread go first.
  fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Event>> {
    let mut state = self.0.state();
    // A consumer that is behind always finds an event ready. Without a pause it would keep its thread, which also draws.
    if state.in_a_row >= YIELD_AFTER {
      state.in_a_row = 0;
      drop(state);
      context.waker().wake_by_ref();
      return Poll::Pending;
    }
    if let Some((event, size)) = state.events.pop_front() {
      state.bytes -= size;
      state.in_a_row += 1;
      drop(state);
      self.0.room.notify_all();
      return Poll::Ready(Some(event));
    }
    state.in_a_row = 0;
    if state.finished {
      return Poll::Ready(None);
    }
    state.waker = Some(context.waker().clone());
    Poll::Pending
  }
}

// Nobody takes what is left.
impl Drop for Events {
  /// Frees what waits and releases the sender.
  fn drop(&mut self) {
    let mut state = self.0.state();
    state.closed = true;
    state.events.clear();
    state.bytes = 0;
    drop(state);
    self.0.room.notify_all();
  }
}

/// Adds `event` to the newest entry when both can be one without a difference to the consumer; gives it back otherwise. Only lines
/// are joined: one that shows nothing adds just its position, and two pieces of the same kind of text become one. Either way the
/// entry takes the later position, as the two are now taken in together.
fn join(state: &mut State, event: Event, size: usize, limit: usize) -> Option<Event> {
  let room = limit.saturating_sub(state.bytes);
  let Some((Event::Line(last, last_position), last_size)) = state.events.back_mut() else { return Some(event) };
  let Event::Line(mut next, position) = event else { return Some(event) };
  let added = if next.is_empty() {
    0
  } else if last.is_empty() {
    // The entry becomes the new line. It was counted as a line without events, so only the events are added.
    let added = size.saturating_sub(size_of::<Event>());
    if added > room {
      return Some(Event::Line(next, position));
    }
    std::mem::swap(last, &mut next);
    added
  } else {
    match (last.as_mut_slice(), next.as_slice()) {
      ([Event::Delta(text)], [Event::Delta(more)]) | ([Event::Pondering(text)], [Event::Pondering(more)])
        if more.len() <= room && text.len() + more.len() <= COALESCE_LIMIT =>
      {
        text.push_str(more);
        more.len()
      }
      _ => return Some(Event::Line(next, position)),
    }
  };
  *last_position = position;
  *last_size += added;
  state.bytes += added;
  None
}

/// About how many bytes an event keeps in memory.
fn size(event: &Event) -> usize {
  let held = match event {
    Event::Delta(text) | Event::Reply(text) | Event::Pondering(text) | Event::Thought(text) => text.len(),
    Event::Turn(text) | Event::Withdrawn(text) | Event::Closed(text) | Event::Unwritable(text) => text.len(),
    Event::Started { session, model } => session.len() + model.len(),
    Event::Accepted { submission, turn } => submission.len() + turn.as_ref().map_or(0, String::len),
    Event::LookedUp { submission, .. } => submission.len(),
    Event::Tool { id, name, summary } => id.len() + name.len() + summary.len(),
    Event::About { id, text } | Event::Output { id, text, .. } => id.len() + text.len(),
    Event::Commands(commands) => commands.iter().map(|command| size_of_val(command) + command.name.len() + command.description.len()).sum(),
    Event::Permission(Request { id, tool, summary, input, suggestions }) => {
      id.len() + tool.len() + summary.len() + json_size(input) + json_size(suggestions)
    }
    Event::EditRequest { id, file } => id.len() + file.as_os_str().len(),
    Event::Finished { error, .. } => error.as_ref().map_or(0, String::len),
    Event::Line(events, _) => events.iter().map(size).sum(),
    Event::Background(tasks) => tasks.iter().map(|task| size_of_val(task) + task.id.len() + task.description.len()).sum(),
    Event::Window(_) | Event::Context(_) | Event::Spent { .. } | Event::Usage(_) | Event::Interrupted => 0,
  };
  size_of::<Event>() + held
}

/// About how many bytes a JSON value keeps beside itself.
fn json_size(value: &Value) -> usize {
  match value {
    Value::String(text) => text.len(),
    Value::Array(values) => values.iter().map(|value| size_of::<Value>() + json_size(value)).sum(),
    Value::Object(fields) => fields.iter().map(|(key, value)| size_of::<String>() + key.len() + size_of::<Value>() + json_size(value)).sum(),
    Value::Null | Value::Bool(_) | Value::Number(_) => 0,
  }
}
