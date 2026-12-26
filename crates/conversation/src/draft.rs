//! Conversations that were written but not started: the message with its attachments and choices, one JSON file each.

use crate::{
  store::write_file,
  transcript::{new_id, now, title_of},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// An issue or pull request added to a message for a new conversation. It is shown as a strip over the box instead of as text in
/// it, and goes in front of what the user wrote when the conversation starts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskContext {
  /// Whether it is a pull request rather than an issue.
  pub pull: bool,
  pub number: u64,
  /// Its web address, which tells one item from another.
  pub url: String,
  pub title: String,
  /// What the assistant is told about it, including the line that links the conversation to an issue.
  pub text: String,
}

/// How a task context and the user's words become one message.
impl TaskContext {
  /// The first message of the conversation: the item, then what the user wrote about it.
  pub fn message(&self, written: &str) -> String {
    if written.trim().is_empty() {
      self.text.clone()
    } else {
      format!("{}\n\n{written}", self.text)
    }
  }
}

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
  /// The issue or pull request the message is about.
  pub context: Option<TaskContext>,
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

  /// Whether there is nothing in it worth keeping: no text, nothing attached and no issue added.
  pub fn is_empty(&self) -> bool {
    self.text.trim().is_empty() && self.attachments.is_empty() && self.context.is_none()
  }

  /// The name it is listed under: its first written line, as a started conversation is named, or else the added item's title.
  pub fn title(&self) -> String {
    let written = title_of(self.text.trim_start());
    // Before anything is written, the added item is what tells this draft from the others.
    let title = match &self.context {
      Some(context) if written.is_empty() => title_of(&context.title),
      _ => written,
    };
    match title {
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
