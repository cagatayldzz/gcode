//! What the tests of a flooding assistant (`fixtures/flood.sh`) share.

use std::path::PathBuf;
use ws_conversation::Event;

/// The rounds the stand-in writes: about 20 MB in all.
pub const ROUNDS: usize = 100;

/// The program and arguments of the stand-in.
pub fn flood() -> (String, Vec<String>) {
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/flood.sh");
  ("/bin/sh".into(), vec![script.display().to_string(), ROUNDS.to_string()])
}

/// What was read so far, so that anything lost, repeated or out of order fails at once.
#[derive(Default)]
pub struct Seen {
  pub pieces: usize,
  pub replies: usize,
  pub outputs: usize,
  pub asked: bool,
  pub finished: bool,
}

// Fed one line of the run at a time.
impl Seen {
  /// Checks that each event of a line is the next one the stand-in wrote.
  pub fn take(&mut self, events: &[Event]) {
    for event in events {
      match event {
        // Several pieces may have been joined into one.
        Event::Delta(text) => {
          for piece in text.split_terminator(',') {
            assert_eq!(piece.parse(), Ok(self.pieces));
            self.pieces += 1;
          }
        }
        Event::Reply(text) => {
          assert_eq!(text.split(' ').next().and_then(|number| number.parse().ok()), Some(self.replies));
          assert_eq!(self.pieces, (self.replies + 1) * 200, "a reply overtook its pieces");
          self.replies += 1;
        }
        Event::Output { id, .. } => {
          assert_eq!(id.parse(), Ok(self.outputs));
          self.outputs += 1;
        }
        Event::Permission(_) => {
          assert_eq!((self.replies, self.outputs), (ROUNDS, ROUNDS));
          self.asked = true;
        }
        Event::Finished { .. } => self.finished = true,
        _ => {}
      }
    }
  }
}
