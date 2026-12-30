//! What a phone can start a conversation with, and the check of what it picked. The application fills `StartOptions` from its
//! settings; the phone is sent it as it is, and a choice is checked against a freshly filled one, so that what the phone was
//! shown and what is accepted cannot differ.

use serde::{Deserialize, Serialize};

/// What one conversation is started with. The phone sends every part it showed, so nothing is filled in from defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartChoice {
  /// The id of the assistant.
  pub assistant: String,
  /// The id of an added account; empty is the assistant's own sign-in.
  #[serde(default)]
  pub account: String,
  /// The model, reasoning level and permission mode by name; `None` leaves each to the assistant.
  #[serde(default)]
  pub model: Option<String>,
  #[serde(default)]
  pub effort: Option<String>,
  #[serde(default)]
  pub mode: Option<String>,
}

/// One sign-in of an assistant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartAccount {
  /// Empty for the assistant's own sign-in.
  pub id: String,
  pub name: String,
}

/// One model of an assistant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartModel {
  pub name: String,
  /// What it is called on screen.
  pub title: String,
  /// The reasoning levels it takes; empty takes all of the assistant's.
  pub levels: Vec<String>,
}

/// One permission mode of an assistant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartMode {
  pub name: String,
  pub title: String,
  pub description: String,
  /// Why it cannot be picked from a phone, in words for the user.
  pub disabled: Option<String>,
}

/// One assistant with what it offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StartAssistant {
  pub id: String,
  pub name: String,
  /// Why no conversation can be started with it, in words for the user.
  pub disabled: Option<String>,
  pub accounts: Vec<StartAccount>,
  pub models: Vec<StartModel>,
  pub efforts: Vec<String>,
  pub modes: Vec<StartMode>,
  /// What the computer's settings would start it with.
  pub defaults: StartChoice,
}

/// What a new conversation in one project can be started with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StartOptions {
  /// Why nothing can be started in the project, in words for the user.
  pub blocked: Option<String>,
  /// The assistant the computer's settings would use; `None` when there is none.
  pub assistant: Option<String>,
  pub assistants: Vec<StartAssistant>,
}

/// The part of a choice that the computer no longer offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPart {
  Assistant,
  Account,
  Model,
  Effort,
  Mode,
}

/// Why a choice is not started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartRefusal {
  /// It was offered once and is not any more, so the phone has to read the choices again.
  Stale(StartPart),
  /// It is offered but cannot be used, for the reason already in words.
  Disabled(String),
}

// Checking a choice.
impl StartOptions {
  /// Whether a conversation may be started with `choice`. Every named part has to be offered as it is written.
  pub fn check(&self, choice: &StartChoice) -> Result<(), StartRefusal> {
    // The project's own reason comes first, since no other pick would help.
    if let Some(reason) = &self.blocked {
      return Err(StartRefusal::Disabled(reason.clone()));
    }
    let stale = StartRefusal::Stale;
    let assistant = self.assistants.iter().find(|one| one.id == choice.assistant).ok_or(stale(StartPart::Assistant))?;
    if let Some(reason) = &assistant.disabled {
      return Err(StartRefusal::Disabled(reason.clone()));
    }
    if !assistant.accounts.iter().any(|account| account.id == choice.account) {
      return Err(stale(StartPart::Account));
    }
    let model = match &choice.model {
      Some(name) => Some(assistant.models.iter().find(|model| &model.name == name).ok_or(stale(StartPart::Model))?),
      None => None,
    };
    if let Some(effort) = &choice.effort {
      // A level the assistant has but the picked model does not take is as stale as one that is gone.
      let taken = model.is_none_or(|model| model.levels.is_empty() || model.levels.contains(effort));
      if !taken || !assistant.efforts.contains(effort) {
        return Err(stale(StartPart::Effort));
      }
    }
    if let Some(name) = &choice.mode {
      let mode = assistant.modes.iter().find(|mode| &mode.name == name).ok_or(stale(StartPart::Mode))?;
      if let Some(reason) = &mode.disabled {
        return Err(StartRefusal::Disabled(reason.clone()));
      }
    }
    Ok(())
  }
}
