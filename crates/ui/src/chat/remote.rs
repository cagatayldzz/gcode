//! What the paired phone does with a conversation. It does what the controls of the window do, but never asks a question on this
//! computer: what needs one is refused with the reason, which the phone shows.

use super::*;
use crate::strings::tr;
use serde_json::{json, Value};
use ws_remote::{review_of, Decision, Refusal};

/// The words for why the phone may not agree to a request.
fn refused(refusal: Refusal) -> String {
  match refusal {
    Refusal::Stale => tr("remoteStale"),
    Refusal::TooLarge => tr("remoteTooLarge"),
  }
  .to_string()
}

/// Text was added to the reply being written. A watching phone is told this way, since a conversation that is out of sight here
/// is not drawn again for it, and so does not notify its observers.
pub(crate) struct TextStreamed;

// Emitted as the reply streams in.
impl EventEmitter<TextStreamed> for Chat {}

// The actions of the phone.
impl Chat {
  /// Sends a message written on the phone, queues it while the assistant works, or takes it as the answer to a waiting question.
  pub(crate) fn remote_send(&mut self, message: String, cx: &mut Context<Self>) -> Result<(), String> {
    let asked = self.conversation.waiting.iter().find(|request| request.tool == QUESTION_TOOL).map(|request| request.id.clone());
    if let Some(id) = asked {
      self.send_answers(&id, Some(&message), cx);
      return Ok(());
    }
    self.remote_may_send(cx)?;
    self.stick_to_end();
    self.deliver(message, cx);
    Ok(())
  }

  /// Asks the message at `position` again, as *Try again* does. `at` is the time the phone saw it with, so that a transcript that
  /// moved on does not send another one.
  pub(crate) fn remote_regenerate(&mut self, position: usize, at: u64, cx: &mut Context<Self>) -> Result<(), String> {
    let text = match self.conversation.items.get(position) {
      Some(Item::User { text, at: said }) if *said == at => text.clone(),
      _ => return Err(tr("remoteMessageGone").to_string()),
    };
    if self.conversation.working {
      return Err(tr("remoteBusy").to_string());
    }
    self.remote_may_send(cx)?;
    self.stick_to_end();
    self.take_up_choices(cx);
    self.send(text, cx);
    Ok(())
  }

  /// Why nothing can be sent from the phone now, if something stands in the way.
  fn remote_may_send(&self, cx: &App) -> Result<(), String> {
    if crate::remote_continuation::held(&self.conversation.id, cx) {
      return Err(tr("continuationHeld").to_string());
    }
    // `send` would put the message into the box of this window, where the phone's user cannot see it.
    let elsewhere = self.works_elsewhere() || (self.process.is_none() && self.relay_folder(cx).is_some_and(|folder| busy_elsewhere(&folder)));
    if elsewhere {
      return Err(tr("remoteElsewhere").to_string());
    }
    // Trusting a project or allowing full access is agreed to at the computer only.
    if self.process.is_none() && self.permission_needed(cx).is_some() {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    Ok(())
  }

  /// Sends a picture from the phone with the words about it, in the same way as a typed message.
  pub(crate) fn remote_attach(&mut self, text: &str, picture: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
    let message = with_attachments(text.trim().to_string(), &[picture], &self.conversation.folder);
    self.remote_send(message, cx)
  }

  /// Sends a message with the files the phone attached to it, in the same way as a typed message.
  pub(crate) fn remote_files(&mut self, text: &str, files: &[PathBuf], cx: &mut Context<Self>) -> Result<(), String> {
    let message = with_attachments(text.trim().to_string(), files, &self.conversation.folder);
    self.remote_send(message, cx)
  }

  /// The whole input of a waiting request, with the revision an approval of it has to name.
  pub(crate) fn remote_input(&self, id: &str) -> Result<Value, String> {
    let Some(request) = self.conversation.waiting.iter().find(|request| request.id == id) else { return Err(tr("remoteAnswered").to_string()) };
    let review = review_of(request);
    let input = review.input().map_err(refused)?;
    Ok(json!({ "input": input, "revision": review.revision() }))
  }

  /// Decides about a permission request or a plan.
  pub(crate) fn remote_answer(&mut self, id: &str, decision: Decision, revision: Option<&str>, cx: &mut Context<Self>) -> Result<(), String> {
    let Some(request) = self.conversation.waiting.iter().find(|request| request.id == id) else { return Err(tr("remoteAnswered").to_string()) };
    let plan = request.tool == PLAN_TOOL;
    // A question takes words, not a yes.
    if request.tool == QUESTION_TOOL && decision != Decision::Deny {
      return Err(tr("remoteAnswered").to_string());
    }
    // What is agreed to has to be what was reviewed, not a request that has since taken its place.
    review_of(request).permits(decision, revision).map_err(refused)?;
    match decision {
      Decision::Deny => self.answer(id, false, cx),
      _ if plan => self.approve_plan(id, cx),
      Decision::Always => self.allow_always(id, cx),
      Decision::Allow => self.answer(id, true, cx),
    }
    Ok(())
  }

  /// Sends the answers to the questions of a request.
  pub(crate) fn remote_reply(&mut self, id: &str, answers: &[(String, String)], cx: &mut Context<Self>) -> Result<(), String> {
    let asked = self.conversation.waiting.iter().position(|request| request.id == id && request.tool == QUESTION_TOOL);
    let Some(at) = asked else { return Err(tr("remoteAnswered").to_string()) };
    let request = self.conversation.waiting.remove(at);
    self.picks.retain(|(picked, ..)| picked != id);
    self.write(&self.protocol().answers_line(&request, answers), cx);
    self.changed(cx);
    Ok(())
  }

  /// Ends the running turn. A turn of another running app is not this one's to end.
  pub(crate) fn remote_stop(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    if self.works_elsewhere() {
      return Err(tr("remoteElsewhere").to_string());
    }
    if self.conversation.working {
      self.stop(cx);
    }
    Ok(())
  }

  /// Takes the conversation as read, since the phone's user reads it.
  pub(crate) fn remote_seen(&mut self, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.conversation.unseen) {
      self.changed(cx);
    }
  }
}
