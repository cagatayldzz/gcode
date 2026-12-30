//! What phones asked to be changed, by the id the phone gave each operation. A phone that lost an answer sends the request again
//! under the same id and is told the outcome of the first one, so that nothing is done twice. The record is kept in memory for one
//! run of the server, whose random name the phone learns from `hello`: after a restart the phone knows that it cannot ask.

use crate::review::fingerprint;
use serde_json::{Map, Value};
use std::{
  collections::VecDeque,
  sync::{
    mpsc::{Receiver, RecvTimeoutError, TryRecvError},
    Arc, Mutex, PoisonError,
  },
  time::{Duration, Instant},
};

/// The most operations remembered; the oldest finished one gives way. Only one phone's taps and messages end up here, not its keystrokes.
pub(crate) const KEPT: usize = 256;

/// The answer of the application to a call, as it arrives.
type Answered = Receiver<Result<Value, String>>;

/// How far an operation is.
enum State {
  /// Recorded and not yet handed to the application.
  New,
  Running(Answered),
  Done(Result<Value, String>),
  /// The application dropped the call without saying what became of it.
  Lost,
}

/// One operation. Whoever holds the lock waits for it, so a second request for the same one waits as well.
struct Operation {
  /// What was asked, so that an id is not taken for a different request.
  content: String,
  state: Mutex<State>,
}

// Telling which may be forgotten.
impl Operation {
  /// Whether it has ended. One that is being waited for has not; an answer nobody has read yet is taken over here.
  fn finished(&self) -> bool {
    let Ok(mut state) = self.state.try_lock() else { return false };
    if let State::Running(answered) = &*state {
      match answered.try_recv() {
        Ok(answer) => *state = State::Done(answer),
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => *state = State::Lost,
      }
    }
    matches!(*state, State::Done(_) | State::Lost)
  }
}

/// What is known about a request that carries an operation id.
pub(crate) enum Outcome {
  Answered(Result<Value, String>),
  /// It may still happen or has happened: the phone must not take it for refused.
  Unknown,
  /// The id already names another request.
  Reused,
}

/// The operations of one run of the server.
#[derive(Default)]
pub(crate) struct Ledger {
  operations: Mutex<VecDeque<(String, Arc<Operation>)>>,
}

// Doing each operation once.
impl Ledger {
  /// The outcome of the operation `id`. The first request starts it with `start`; every further one waits for, or reads, the
  /// same outcome. `request` is the request without what differs between two sendings of it.
  pub(crate) fn run(&self, id: &str, request: &Map<String, Value>, patience: Duration, start: impl FnOnce() -> Answered) -> Outcome {
    let content = fingerprint(&canonical(&Value::Object(request.clone())));
    let operation = {
      let mut operations = self.operations.lock().unwrap_or_else(PoisonError::into_inner);
      match operations.iter().find(|(known, _)| known == id) {
        Some((_, operation)) => operation.clone(),
        None => {
          let operation = Arc::new(Operation { content: content.clone(), state: Mutex::new(State::New) });
          operations.push_back((id.to_string(), operation.clone()));
          // Forgetting one that is still under way would have its next sending done again, so it goes last.
          while operations.len() > KEPT {
            let oldest = operations.iter().position(|(_, operation)| operation.finished()).unwrap_or(0);
            operations.remove(oldest);
          }
          operation
        }
      }
    };
    if operation.content != content {
      return Outcome::Reused;
    }
    // One deadline for the lock and the answer: a second sending waits behind the first and must not wait twice as long.
    let until = Instant::now() + patience;
    let mut state = operation.state.lock().unwrap_or_else(PoisonError::into_inner);
    // Started under the lock, so that of two requests arriving together only one starts it.
    if matches!(*state, State::New) {
      *state = State::Running(start());
    }
    if let State::Running(answered) = &*state {
      match answered.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(answer) => *state = State::Done(answer),
        // The answer is still wanted: it stays on its way for the next request.
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => *state = State::Lost,
      }
    }
    match &*state {
      State::Done(answer) => Outcome::Answered(answer.clone()),
      _ => Outcome::Unknown,
    }
  }
}

/// The value written with the keys of every object in order, since a phone does not promise an order.
fn canonical(value: &Value) -> String {
  match value {
    Value::Object(fields) => {
      let mut fields: Vec<_> = fields.iter().collect();
      fields.sort_by_key(|(name, _)| *name);
      let written: Vec<String> = fields.into_iter().map(|(name, value)| format!("{}:{}", Value::from(name.as_str()), canonical(value))).collect();
      format!("{{{}}}", written.join(","))
    }
    Value::Array(entries) => format!("[{}]", entries.iter().map(canonical).collect::<Vec<_>>().join(",")),
    other => other.to_string(),
  }
}
