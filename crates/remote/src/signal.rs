//! How the application tells a watching connection that its conversation changed. A signal holds nothing: the connection asks for
//! the conversation when it is ready to send, so what happens meanwhile is one change and nothing piles up for a slow phone.

use std::sync::{
  mpsc::{self, Receiver, SyncSender, TrySendError},
  Arc, Weak,
};

/// The application's end. The connection ends once every clone is dropped.
#[derive(Clone)]
pub struct Signal {
  raised: SyncSender<()>,
  watching: Weak<()>,
}

// Raising.
impl Signal {
  /// A signal with the receiving end of its connection. The connection keeps `Arc` for as long as it watches.
  pub(crate) fn channel() -> (Self, Receiver<()>, Arc<()>) {
    // Room for one: a second signal before the first is taken says nothing new.
    let (raised, changes) = mpsc::sync_channel(1);
    let alive = Arc::new(());
    (Self { raised, watching: Arc::downgrade(&alive) }, changes, alive)
  }

  /// Says that something changed, without ever waiting. False once the connection is gone.
  pub fn raise(&self) -> bool {
    !matches!(self.raised.try_send(()), Err(TrySendError::Disconnected(())))
  }

  /// Gone once the connection ends, so that the application can stop observing without holding the sending end.
  pub fn watching(&self) -> Weak<()> {
    self.watching.clone()
  }
}
