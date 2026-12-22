//! The live picture of a simulator: AXe writes the raw pixels of the screen one picture after the other, and the newest one is kept.
//! Raw pixels need no decoding and come at the screen's own pace; its compressed formats manage a few pictures a second.

use std::{
  io::Read as _,
  path::Path,
  process::{Child, Command, Stdio},
  sync::{Arc, Mutex},
};

/// The pictures a second asked for.
const PICTURES_A_SECOND: &str = "30";

/// How much smaller than the screen the pictures are: half of a phone's pixels still fills the panel sharply.
pub const STREAM_SCALE: f32 = 0.5;

/// The shape of the pictures of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
  pub width: u32,
  pub height: u32,
}

impl Geometry {
  /// The shape for a screen of `width` by `height` points at `scale` pixels a point.
  pub fn of(width: u32, height: u32, scale: f32) -> Geometry {
    let pixels = |points: u32| ((points as f32 * scale).round() * STREAM_SCALE).floor() as u32;
    Geometry { width: pixels(width), height: pixels(height) }
  }

  /// The bytes of one row in the stream: rows are padded to a multiple of 64.
  pub fn stride(self) -> usize {
    (self.width as usize * 4).next_multiple_of(64)
  }

  /// The bytes of one picture in the stream.
  pub fn bytes(self) -> usize {
    self.stride() * self.height as usize
  }

  /// A picture of the stream without the padding at the end of its rows.
  pub fn unpad(self, picture: &[u8]) -> Vec<u8> {
    let row = self.width as usize * 4;
    picture.chunks_exact(self.stride()).flat_map(|line| &line[..row]).copied().collect()
  }
}

/// The newest picture and how many different ones came before it.
type Latest = Arc<Mutex<Option<(u64, Arc<Vec<u8>>)>>>;

/// A running stream. Dropping it stops the program.
#[derive(Debug)]
pub struct Stream {
  child: Option<Child>,
  latest: Latest,
  geometry: Geometry,
}

impl Stream {
  /// Starts AXe on a device whose pictures have `geometry`; `None` when it cannot be run.
  pub fn start(program: &Path, id: &str, geometry: Geometry) -> Option<Stream> {
    let mut child = Command::new(program)
      .args(["stream-video", "--udid", id, "--fps", PICTURES_A_SECOND, "--format", "bgra", "--scale", &STREAM_SCALE.to_string()])
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .ok()?;
    let mut output = child.stdout.take()?;
    let latest: Latest = Arc::default();
    let kept = latest.clone();
    // Reading blocks until the next picture, so it has a thread of its own. It ends when the program does.
    std::thread::spawn(move || {
      let (mut picture, mut previous, mut number) = (vec![0; geometry.bytes()], Vec::new(), 0);
      while !picture.is_empty() && output.read_exact(&mut picture).is_ok() {
        // A screen that stands still is sent again and again; only a change is handed on.
        if picture != previous {
          number += 1;
          *lock(&kept) = Some((number, Arc::new(geometry.unpad(&picture))));
          previous.clone_from(&picture);
        }
      }
      // A stream that ended has no current picture: screenshots take over.
      *lock(&kept) = None;
    });
    Some(Stream { child: Some(child), latest, geometry })
  }

  /// The shape of the pictures.
  pub fn geometry(&self) -> Geometry {
    self.geometry
  }

  /// The newest picture and its number, once one has arrived.
  pub fn latest(&self) -> Option<(u64, Arc<Vec<u8>>)> {
    lock(&self.latest).clone()
  }
}

impl Drop for Stream {
  /// Stops the program.
  fn drop(&mut self) {
    if let Some(child) = self.child.take() {
      super::stop_in_background(child);
    }
  }
}

/// The value behind a lock, whatever happened to another holder of it.
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
