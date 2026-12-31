//! Redrawing a conversation while its answer streams in: at most once a frame, and not at all while it is out of sight.

use super::*;
use crate::stream_pace::FRAME;

// The timer and the visibility around [`crate::stream_pace::StreamPace`].
impl Chat {
  /// Text was added to the transcript; draws it now or with the running frame.
  pub(super) fn text_streamed(&mut self, cx: &mut Context<Self>) {
    // What is out of sight is drawn from the transcript once it is shown.
    if !self.shown || !self.pace.text() {
      return;
    }
    cx.notify();
    self._frame = Some(cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(FRAME).await;
      let more = this.update(cx, |this, cx| {
        let held = this.pace.frame_ended();
        if held {
          cx.notify();
        }
        held
      });
      if !matches!(more, Ok(true)) {
        break;
      }
    }));
  }

  /// Ends the running frame, because everything is drawn now or nothing is on screen.
  pub(super) fn end_frame(&mut self) {
    self.pace.reset();
    self._frame = None;
  }

  /// Records whether the conversation is the one on screen. One that comes into sight is drawn with all that arrived meanwhile.
  pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
    if self.shown == shown {
      return;
    }
    self.shown = shown;
    self.end_frame();
    if shown {
      self.visit();
      cx.notify();
    }
  }
}
