//! What the paired phone does with a conversation. It does what the controls of the window do, but never asks a question on this
//! computer: what needs one is refused with the reason, which the phone shows.

use super::*;
use crate::strings::tr;
use serde_json::{json, Value};
use ws_remote::{review_of, Decision, Refusal, StartAccount, StartAssistant, StartChoice, StartMode, StartModel, StartOptions};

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

  /// What the phone's message box offers: what the card of the model on this computer offers for the assistant the next
  /// message goes to, with what is picked there. Beside it, the account whose limits the meter shows.
  pub(crate) fn remote_composer(&self, cx: &App) -> Result<(Value, (String, Option<String>)), String> {
    let (offer, choice) = self.remote_offer(cx)?;
    let reported = self.options(cx).map(|options| options.reported).unwrap_or_default();
    // A conversation about to move is metered on the account it moves to.
    let moving = self.next_selection(cx).filter(|(next, _)| next.id == offer.id && next.id != self.conversation.assistant);
    let account = moving.map_or_else(|| self.conversation.account.clone(), |(_, account)| account);
    let value = json!({
      "assistant": offer.id,
      "models": offer.models,
      "efforts": offer.efforts,
      "modes": offer.modes,
      "model": choice.model,
      "effort": choice.effort,
      "mode": choice.mode,
      "reported": reported,
    });
    Ok((value, (offer.id, account)))
  }

  /// Takes up the model, reasoning level and permission mode the phone picked, as the card of the model does: a running turn
  /// keeps what it started with.
  pub(crate) fn remote_choose(
    &mut self,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.works_elsewhere() {
      return Err(tr("remoteElsewhere").to_string());
    }
    let (offer, current) = self.remote_offer(cx)?;
    let agent = offer.id.clone();
    // Checked as a start from the phone is, so that only what was shown and allowed there is taken.
    let picked = StartChoice { assistant: agent.clone(), account: String::new(), model, effort, mode };
    let options = StartOptions { blocked: None, assistant: None, assistants: vec![offer] };
    options.check(&picked).map_err(crate::workspace::remote_start_refused)?;
    // Only what differs is applied, since each change ends the process started with the old choice.
    if picked.model != current.model {
      self.card_action(CardAction::Model { agent, name: picked.model }, cx);
    }
    if picked.effort != current.effort {
      self.card_action(CardAction::Effort(picked.effort), cx);
    }
    if picked.mode != current.mode {
      self.card_action(CardAction::Mode(picked.mode), cx);
    }
    Ok(())
  }

  /// The assistant the next message goes to with what it offers here, and what is chosen of it.
  fn remote_offer(&self, cx: &App) -> Result<(StartAssistant, StartChoice), String> {
    let options = self.options(cx).ok_or_else(|| tr("remoteNoAssistant").to_string())?;
    let listed = options.agents.into_iter().find(|agent| agent.id == options.current);
    let listed = listed.ok_or_else(|| tr("remoteNoAssistant").to_string())?;
    // Full access is confirmed once per project, on the computer.
    let confirmed = self.settings.read(cx).trust.full_access_confirmed(&crate::trust_gate::key(&self.conversation.project));
    let choice =
      StartChoice { assistant: listed.id.clone(), account: String::new(), model: options.model, effort: options.effort, mode: options.mode };
    let offer = StartAssistant {
      id: listed.id,
      name: listed.name,
      disabled: None,
      accounts: vec![StartAccount { id: String::new(), name: String::new() }],
      models: listed
        .models
        .into_iter()
        .map(|model| StartModel { title: model.title.unwrap_or_else(|| model.name.clone()), name: model.name, levels: model.levels })
        .collect(),
      efforts: options.efforts.into_iter().map(|effort| effort.name).collect(),
      modes: options
        .modes
        .into_iter()
        .map(|mode| StartMode {
          title: mode.title.unwrap_or_else(|| mode.name.clone()),
          description: mode.description.unwrap_or_default(),
          disabled: (mode.unrestricted && !confirmed).then(|| tr("remoteNeedsPermission").to_string()),
          name: mode.name,
        })
        .collect(),
      defaults: choice.clone(),
    };
    Ok((offer, choice))
  }

  /// Takes the conversation as read, since the phone's user reads it.
  pub(crate) fn remote_seen(&mut self, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.conversation.unseen) {
      self.changed(cx);
    }
  }
}
