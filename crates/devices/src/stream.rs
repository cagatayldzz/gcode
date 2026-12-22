//! The live picture of a simulator: AXe writes JPEG pictures one after the other, and the newest one is kept.

use std::{
  io::Read as _,
  path::Path,
  process::{Child, Command, Stdio},
  sync::{Arc, Mutex},
};

/// The pictures a second asked for: enough to follow a finger, without keeping a core busy.
const PICTURES_A_SECOND: &str = "15";

/// The first bytes of a JPEG.
const START: [u8; 2] = [0xff, 0xd8];

/// The last bytes of a JPEG.
const END: [u8; 2] = [0xff, 0xd9];

/// The most that is held while looking for the end of a picture; more than this is not a picture.
const LIMIT: usize = 32 * 1024 * 1024;

/// A running stream. Dropping it stops the program.
#[derive(Debug)]
pub struct Stream {
  child: Mutex<Child>,
  latest: Arc<Mutex<Option<Vec<u8>>>>,
}

impl Stream {
  /// Starts AXe on a device; `None` when it cannot be run.
  pub fn start(program: &Path, id: &str) -> Option<Stream> {
    let mut child = Command::new(program)
      .args(["stream-video", "--udid", id, "--fps", PICTURES_A_SECOND, "--format", "mjpeg"])
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .ok()?;
    let mut output = child.stdout.take()?;
    let latest = Arc::new(Mutex::new(None));
    let kept = latest.clone();
    // Reading blocks for as long as the screen stands still, so it has a thread of its own. It ends when the program does.
    std::thread::spawn(move || {
      let (mut held, mut part) = (Vec::new(), vec![0; 64 * 1024]);
      while let Ok(read @ 1..) = output.read(&mut part) {
        held.extend_from_slice(&part[..read]);
        while let Some(picture) = next_picture(&mut held) {
          *lock(&kept) = Some(picture);
        }
        if held.len() > LIMIT {
          held.clear();
        }
      }
      // A stream that ended has no current picture: screenshots take over.
      *lock(&kept) = None;
    });
    Some(Stream { child: Mutex::new(child), latest })
  }

  /// The newest picture, once one has arrived.
  pub fn latest(&self) -> Option<Vec<u8>> {
    lock(&self.latest).clone()
  }
}

impl Drop for Stream {
  /// Stops the program and collects it.
  fn drop(&mut self) {
    let child = self.child.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _ = child.kill();
    let _ = child.wait();
  }
}

/// The value behind a lock, whatever happened to another holder of it.
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the first whole JPEG out of `held`, with whatever stands before it (headers between pictures). `None` until one is whole.
pub fn next_picture(held: &mut Vec<u8>) -> Option<Vec<u8>> {
  let find = |bytes: &[u8], mark: [u8; 2]| bytes.windows(2).position(|pair| pair == mark);
  let start = find(held, START)?;
  let end = start + 2 + find(&held[start + 2..], END)? + 2;
  let picture = held[start..end].to_vec();
  held.drain(..end);
  Some(picture)
}
