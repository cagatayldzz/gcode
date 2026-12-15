//! Lets one repository read run at a time. Requests that arrive while it runs are folded into a single follow-up, so a burst of
//! changes (a branch switch, a checkout, saving many files) costs one more read instead of one per request.

/// The state of the read in flight and of what is waiting behind it. `T` is what a request wants done once its read is shown.
#[derive(Debug, Default)]
pub struct RefreshGate<T> {
  running: bool,
  /// `Some` when a request arrived during the read; the inner value is the newest payload any of them carried.
  waiting: Option<Option<T>>,
}

impl<T> RefreshGate<T> {
  /// An idle gate.
  pub fn new() -> Self {
    Self { running: false, waiting: None }
  }

  /// A read is asked for. Returns whether it may start now; otherwise it waits for [`RefreshGate::finish`]. Of several waiting
  /// requests the newest payload is kept, but a request without one does not drop an earlier request's payload.
  pub fn request(&mut self, payload: Option<T>) -> bool {
    if !self.running {
      self.running = true;
      return true;
    }
    let kept = self.waiting.take().flatten();
    self.waiting = Some(payload.or(kept));
    false
  }

  /// The read in flight ended. Returns the payload of the follow-up read when requests waited, and keeps the gate busy for it.
  pub fn finish(&mut self) -> Option<Option<T>> {
    self.running = self.waiting.is_some();
    self.waiting.take()
  }

  /// Whether a read is in flight.
  pub fn is_running(&self) -> bool {
    self.running
  }
}
