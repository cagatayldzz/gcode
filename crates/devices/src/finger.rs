//! The finger on a device's screen. A touch takes the device a moment, so the strokes wait their turn on a thread of their own, in
//! the order they were made; of the moves that gathered in the meantime only the newest is sent, which keeps the device under the
//! pointer instead of trailing further and further behind it.

use super::{Device, Place, Stroke};
use std::sync::mpsc::{channel, Receiver, Sender};

/// How often a lift that failed is tried again: a finger left down would hold the screen until the next touch.
const LIFTS: usize = 3;

/// One stroke: what the finger does, where, and the size of the picture the place was taken from.
type Made = (Stroke, Place, (u32, u32));

/// The finger of one device. Dropping it lifts a finger that is still down and ends its thread.
#[derive(Debug)]
pub struct Finger {
  strokes: Sender<Made>,
}

impl Finger {
  /// A finger on `device`; `failed` is told why a touch did not arrive, once for each press.
  pub fn new(device: Device, failed: impl Fn(String) + Send + 'static) -> Finger {
    let (strokes, made) = channel();
    std::thread::spawn(move || follow(&device, &made, &failed));
    Finger { strokes }
  }

  /// Puts the finger down, moves it or lifts it, without waiting for the device.
  pub fn touch(&self, stroke: Stroke, at: Place, size: (u32, u32)) {
    // The thread only ends when this sender is gone, so the send cannot fail while the finger lives.
    let _ = self.strokes.send((stroke, at, size));
  }
}

/// Sends the strokes one after the other until the finger is dropped.
fn follow(device: &Device, made: &Receiver<Made>, failed: &dyn Fn(String)) {
  let (mut next, mut down, mut told) = (None, None, false);
  while let Some(mut stroke) = next.take().or_else(|| made.recv().ok()) {
    // A move that a later move has overtaken is left out; a lift or a press is never skipped.
    while stroke.0 == Stroke::Move {
      match made.try_recv() {
        Ok(later) if later.0 == Stroke::Move => stroke = later,
        Ok(later) => {
          next = Some(later);
          break;
        }
        Err(_) => break,
      }
    }
    let (kind, at, size) = stroke;
    if kind == Stroke::Down {
      told = false;
    }
    down = (kind != Stroke::Up).then_some((at, size));
    let tries = if kind == Stroke::Up { LIFTS } else { 1 };
    let mut sent = device.touch(kind, at, size);
    for _ in 1..tries {
      if sent.is_ok() {
        break;
      }
      sent = device.touch(kind, at, size);
    }
    if let Err(message) = sent {
      if !told {
        told = true;
        failed(message);
      }
    }
  }
  if let Some((at, size)) = down {
    let _ = device.touch(Stroke::Up, at, size);
  }
}
