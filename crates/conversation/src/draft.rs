//! Conversations that were written but not started: the message with its attachments and choices, one JSON file each.

use crate::{
  store::write_file,
  transcript::{new_id, now, title_of},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A message for a new conversation that was not sent yet, with everything needed to go on writing it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadDraft {
  pub id: String,
  /// The project the conversation will start in.
  pub project: PathBuf,
  pub text: String,
  /// What is attached to it, in the order their marks are numbered. Drafts saved before other files than pictures were kept
  /// here call it `images`.
  #[serde(alias = "images")]
  pub attachments: Vec<PathBuf>,
  /// The long pastes behind the `[Pasted text #N …]` marks of the text, in the order of their numbers.
  pub pasted: Vec<String>,
  /// The branch name entered for its work; empty leaves the name to the app.
  pub branch: String,
  pub assistant: String,
  /// The names of the chosen model, mode and effort; `None` leaves them to the assistant.
  pub model: Option<String>,
  pub mode: Option<String>,
  pub effort: Option<String>,
  /// The sign-in picked for it: the id of an added account, or an empty text for the agent's own; `None` follows the settings.
  pub account: Option<String>,
  /// When it was last changed, in seconds since the epoch.
  pub updated: u64,
  /// When it was begun, in seconds since the epoch; zero in a draft saved before this was kept.
  pub created: u64,
}

impl ThreadDraft {
  /// An empty draft with an id of its own.
  pub fn new() -> Self {
    let at = now();
    Self { id: new_id(), updated: at, created: at, ..Self::default() }
  }

  /// When it was begun. An older draft goes by its last change.
  pub fn started(&self) -> u64 {
    if self.created > 0 {
      self.created
    } else {
      self.updated
    }
  }

  /// Whether there is nothing in it worth keeping: no text and nothing attached.
  pub fn is_empty(&self) -> bool {
    self.text.trim().is_empty() && self.attachments.is_empty()
  }

  /// The name it is listed under: its first written line, as a started conversation is named.
  pub fn title(&self) -> String {
    match title_of(self.text.trim_start()) {
      title if title.is_empty() => "New thread".to_string(),
      title => title,
    }
  }

  /// Takes over what was written in `newer`, keeping the id. Returns whether anything differs; only then does its time move, so that
  /// opening a draft does not put it on top of the list.
  pub fn revise(&mut self, newer: Self) -> bool {
    // Its beginning stays; an older draft settles on the time of its last change, so that writing on does not move it.
    let newer = Self { id: self.id.clone(), updated: self.updated, created: self.started(), ..newer };
    if *self == newer {
      return false;
    }
    *self = Self { updated: now(), ..newer };
    true
  }
}

/// Writes a draft to its file in `folder`, readable by the user only, replacing it whole.
pub fn save_draft(folder: &Path, draft: &ThreadDraft) -> Result<(), String> {
  write_file(folder, &draft.id, draft)
}

/// Every saved draft of `folder`. A file that cannot be read is left alone.
pub fn load_drafts(folder: &Path) -> Vec<ThreadDraft> {
  let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
  entries
    .filter_map(Result::ok)
    .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json"))
    .filter_map(|entry| serde_json::from_slice::<ThreadDraft>(&std::fs::read(entry.path()).ok()?).ok())
    // Without an id it could be neither opened nor deleted.
    .filter(|draft| !draft.id.is_empty() && !draft.is_empty())
    .collect()
}
