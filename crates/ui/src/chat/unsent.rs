//! What is in the box of a conversation and not sent yet is saved with the conversation, so that closing the app, or starting
//! another build of it, loses nothing that was written.

use super::*;
use std::{borrow::Cow, time::Duration};
use ws_conversation::Unsent;

/// How long typing pauses before the box is saved.
const SAVE_AFTER: Duration = Duration::from_millis(400);

// Keeping the box in the conversation, saving it and putting it back.
impl Chat {
  /// Whether the conversation already says what the box holds. Compared in place, since this is asked after every change of the
  /// view, also while a reply streams.
  fn unsent_is_current(&self, text: &str) -> bool {
    let empty = text.trim().is_empty() && self.attachments.is_empty() && self.replying.is_none() && self.cites.is_empty();
    match &self.conversation.unsent {
      None => empty,
      Some(kept) => {
        !empty
          && kept.text == text
          && kept.attachments == self.attachments
          && kept.reply == self.replying
          && kept.quotes.len() == self.cites.len()
          && kept.quotes.iter().zip(&self.cites).all(|((quote, comment), cite)| *quote == cite.quote && *comment == cite.comment)
      }
    }
  }

  /// Takes what the box holds into the conversation and saves it once typing pauses; an emptied box is saved at once, so that a
  /// sent message does not come back.
  pub(super) fn keep_unsent(&mut self, cx: &mut Context<Self>) {
    let input = self.input.read(cx);
    // Borrowed where the box keeps the text in one piece, as this is asked far more often than there is something new to keep.
    if self.unsent_is_current(&Cow::from(input.text().slice(..))) {
      return;
    }
    let text = input.value();
    let written = Unsent {
      // The long pastes are only needed while a mark of the text names one.
      pasted: if self.pasted.is_empty() || crate::pasted::expanded(&text, &self.pasted) == *text { Vec::new() } else { self.pasted.clone() },
      text: text.to_string(),
      attachments: self.attachments.clone(),
      reply: self.replying.clone(),
      quotes: self.cites.iter().map(|cite| (cite.quote.clone(), cite.comment.clone())).collect(),
    };
    let empty = written.text.trim().is_empty() && written.attachments.is_empty() && written.reply.is_none() && written.quotes.is_empty();
    self.conversation.unsent = (!empty).then_some(written);
    if empty {
      self._unsent = None;
      self.save_later(cx);
      return;
    }
    // A newer change replaces the wait for the one before it.
    self._unsent = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SAVE_AFTER).await;
      let _ = this.update(cx, |this, cx| {
        this._unsent = None;
        this.save_later(cx);
      });
    }));
  }

  /// Saves what still waits for the pause, before the conversation's view or the app goes away.
  pub(super) fn flush_unsent(&mut self) {
    if self._unsent.take().is_none() {
      return;
    }
    // No window is left to tell, so a failure goes to the log.
    if let Err(error) = self.save_now() {
      ws_activity::error("conversations", || format!("the unsent message was not saved: {error}"));
    }
  }

  /// Puts what was saved back into the box.
  pub(super) fn restore_unsent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(kept) = self.conversation.unsent.clone() else { return };
    // Before the text, whose marks name them.
    self.attachments = kept.attachments;
    self.marked = crate::attachment_marks::marked_among(&kept.text, &self.attachments);
    self.pasted = kept.pasted;
    self.replying = kept.reply;
    self.cites = kept.quotes.into_iter().map(|(quote, comment)| cite::Cite { quote, comment }).collect();
    self.input.update(cx, |input, cx| crate::message_box::write(input, kept.text, window, cx));
    crate::attachment_view::sync_tokens(&self.input, &self.attachments, cx);
  }
}
