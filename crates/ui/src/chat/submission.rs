//! What becomes of a message between the box and the assistant's confirmation. One that was written but never confirmed is not
//! sent again by itself: the user is asked, and a program that keeps the name of a message is asked first whether it has it.

use super::*;
use crate::strings::tr;
use ws_conversation::Submission;

/// A message the user sends again, which waits for the program to say whether it already has the earlier one.
pub(super) struct Recheck {
  /// The name of the unconfirmed submission, which the history is searched for.
  earlier: String,
  /// The message that takes its place if the program does not have it. Until then the earlier one stays on the conversation, so
  /// that a stop or a lost process leaves the question to the user.
  next: Submission,
  /// The history was asked of the current process.
  pub(super) asked: bool,
}

// Keeping track of the message on its way.
impl Chat {
  /// The unconfirmed submission that sending `message` would repeat, if the program can be asked whether it has it.
  pub(super) fn repeats(&self, message: &str) -> Option<String> {
    // A session that is gone has no history to ask for.
    self.conversation.session.as_ref()?;
    let earlier = self.conversation.unconfirmed().filter(|earlier| earlier.text == message)?;
    self.protocol().lookup_line(&earlier.id).map(|_| earlier.id.clone())
  }

  /// Notes the message that is about to be queued, and `earlier`, the one it repeats.
  pub(super) fn submitting(&mut self, next: Submission, earlier: Option<String>) {
    match earlier {
      Some(earlier) => {
        // One left by an earlier run of the app may still say that it was only written.
        if let Some(old) = &mut self.conversation.submission {
          old.state = SubmissionState::Uncertain;
        }
        self.recheck = Some(Recheck { earlier, next, asked: false });
      }
      None => {
        self.recheck = None;
        self.conversation.submission = Some(next);
      }
    }
  }

  /// Called when the queued message is ready to be written. Returns whether it has to wait for the history.
  pub(super) fn awaits_history(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(recheck) = &mut self.recheck else { return false };
    if !std::mem::replace(&mut recheck.asked, true) {
      let earlier = recheck.earlier.clone();
      if let Some(line) = self.protocol().lookup_line(&earlier) {
        self.write(&line, cx);
      }
    }
    true
  }

  /// The program said whether it has the earlier message: if so nothing more is sent, otherwise the message goes now.
  pub(super) fn looked_up(&mut self, submission: &str, found: bool, cx: &mut Context<Self>) {
    let Some(recheck) = self.recheck.take_if(|recheck| recheck.earlier == submission) else { return };
    if !found {
      self.conversation.submission = Some(recheck.next);
      self.flush(cx);
      return;
    }
    self.queued.clear();
    self.conversation.submission = None;
    self.conversation.working = false;
    self.conversation.items.push(Item::failure(tr("submissionReceived")));
    self.mark_busy(false);
    cx.emit(ChatEvent::TurnEnded);
    self.rest(cx);
    self.changed(cx);
  }

  /// Forgets a message that is certain never to have left. During a recheck the earlier one stays, still unconfirmed.
  pub(super) fn never_left(&mut self) {
    if self.recheck.take().is_none() {
      self.conversation.submission = None;
    }
  }

  /// The program named the running turn: the name is kept, and a stop that waited for it goes now.
  pub(super) fn turn_named(&mut self, turn: String, cx: &mut Context<Self>) {
    let unnamed = self.turn.replace(turn.clone()).is_none();
    if let Some(submission) = &mut self.conversation.submission {
      submission.turn = Some(turn);
    }
    // Saved, so that a later run of the app knows the message arrived.
    self.save_later(cx);
    // A stop asked for before the turn had a name could not be addressed to it, so it goes now, and only once.
    if unnamed && self.stop != Stop::No && self.conversation.working {
      let line = self.protocol().interrupt_line(self.generation);
      self.write(&line, cx);
    }
  }

  /// Sends the unconfirmed message again, as the user asked.
  fn send_again(&mut self, cx: &mut Context<Self>) {
    // A second press finds the message on its way and does nothing.
    let Some(message) = self.conversation.unconfirmed().map(|submission| submission.text.clone()) else { return };
    self.stick_to_end();
    self.take_up_choices(cx);
    self.send(message, cx);
    cx.notify();
  }

  /// Leaves the unconfirmed message as it is.
  fn dismiss_unconfirmed(&mut self, cx: &mut Context<Self>) {
    if self.conversation.unconfirmed().is_some() {
      self.conversation.submission = None;
      self.changed(cx);
    }
  }

  /// The card that asks what to do with a message the assistant may or may not have.
  pub(super) fn render_unconfirmed(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let submission = self.conversation.unconfirmed().filter(|_| self.queued.is_empty())?;
    let checked = self.conversation.session.is_some() && self.protocol().lookup_line(&submission.id).is_some();
    let detail = if checked { tr("submissionChecked") } else { tr("submissionTwice") };
    let muted = cx.theme().muted_foreground;
    Some(
      Self::request_card(cx)
        .child(Label::new(tr("submissionUnconfirmed")).font_weight(FontWeight::SEMIBOLD))
        .child(div().text_xs().text_color(muted).child(detail))
        .child(
          h_flex()
            .gap_2()
            .justify_end()
            .child(
              Button::new("chat-submission-dismiss")
                .small()
                .outline()
                .label(tr("submissionDismiss"))
                .on_click(cx.listener(|this, _, _, cx| this.dismiss_unconfirmed(cx))),
            )
            .child(
              Button::new("chat-submission-again")
                .small()
                .primary()
                .label(tr("submissionSendAgain"))
                .on_click(cx.listener(|this, _, _, cx| this.send_again(cx))),
            ),
        )
        .into_any_element(),
    )
  }
}
