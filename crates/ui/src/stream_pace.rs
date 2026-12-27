//! How often text that streams into a conversation is drawn. The text itself is taken in as it arrives, so nothing here holds
//! it back: only the redraws of a burst are folded into one per frame.

use std::time::Duration;

/// The time in which further pieces of text share one redraw: a frame of a 60 Hz screen.
pub const FRAME: Duration = Duration::from_millis(16);

/// Where the redraws of the streaming text stand. The caller owns the timer that ends each frame.
#[derive(Debug, Default)]
pub struct StreamPace {
  /// A redraw was made less than a frame ago.
  in_frame: bool,
  /// Text arrived since that redraw.
  held: bool,
}

// The decisions, apart from any clock, so that a recorded stream can be replayed against them.
impl StreamPace {
  /// A piece of text arrived. `true` asks to draw at once and to start the frame; otherwise the running frame draws it.
  pub fn text(&mut self) -> bool {
    if self.in_frame {
      self.held = true;
      return false;
    }
    self.in_frame = true;
    true
  }

  /// The frame ended. `true` asks to draw what was held and to wait another frame; `false` ends the pacing.
  pub fn frame_ended(&mut self) -> bool {
    self.in_frame = std::mem::take(&mut self.held);
    self.in_frame
  }

  /// Something else is drawn, which shows the held text with it, or nothing is on screen. The next text is drawn at once.
  pub fn reset(&mut self) {
    *self = Self::default();
  }
}
