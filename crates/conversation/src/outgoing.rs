//! What goes to the assistant with a message of the user. Everything that is added to the user's words is put together here, so that
//! each addition has a bound, is measured by where it came from and is not sent again to a session that already has it. The user's
//! own words are never cut.

use crate::{referenced_ids, Conversation, Item, Lookup, References};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How many characters of referenced conversations one message may bring without the user being asked first. One conversation
/// stays below it; several long ones go over.
pub const LARGE_ADDITION: usize = 30_000;

/// A rough number of tokens for a number of characters, about four each. It is shown as an estimate; the provider's own count is
/// the one that is billed.
pub fn estimated_tokens(characters: usize) -> usize {
  characters.div_ceil(4)
}

/// How much was added to one message of the user, in characters by where it came from. Only sizes are kept, never the content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Added {
  /// What was said before, for a session that has not heard it.
  pub history: usize,
  /// What conversations joined into this one asked for and changed.
  pub joined: usize,
  /// The transcripts of conversations named by their id.
  pub references: usize,
  /// How many conversations those are.
  pub threads: usize,
  /// Named conversations that were not sent again, as the session has them.
  pub repeated: usize,
  /// Named conversations over the limit of one message, which were not sent.
  pub left_out: usize,
  /// Short remarks of the app, such as that the work was discarded.
  pub notes: usize,
}

/// Totals of one message.
impl Added {
  /// The characters added by everything together.
  pub fn characters(&self) -> usize {
    self.history + self.joined + self.references + self.notes
  }

  /// Whether there is something the user should be told of. The short remarks alone are not.
  pub fn worth_telling(&self) -> bool {
    self.history + self.joined + self.references + self.repeated + self.left_out > 0
  }
}

/// Puts one addition in front of the text and returns its size.
fn lead(text: &mut String, note: &str) -> usize {
  *text = format!("{note}\n\n{text}");
  note.chars().count()
}

/// Composing what is sent.
impl Conversation {
  /// The characters of referenced conversations `message` would bring along now, to ask the user before a large addition.
  pub fn reference_size(&self, message: &str, store: &Path) -> usize {
    self.lookup().read(message, store).characters()
  }

  /// Whether `message` names another conversation, which has to be read from disk before the message can be composed.
  pub fn names_others(&self, message: &str) -> bool {
    referenced_ids(message).into_iter().any(|id| id != self.id)
  }

  /// What is needed to read what a message brings along, apart from the conversation itself.
  pub fn lookup(&self) -> Lookup {
    Lookup::of(self)
  }

  /// What the assistant is given for the message the user has just added with [`Conversation::said`]. The notes that are said once
  /// are used up, and what was added is kept with the message.
  pub fn compose_outgoing(&mut self, message: &str, store: &Path) -> (String, Added) {
    let found = self.lookup().read(message, store);
    self.compose_with(message, found)
  }

  /// The same with the named conversations already read, so that nothing here touches the disk.
  pub fn compose_with(&mut self, message: &str, found: References) -> (String, Added) {
    let mut added = Added { threads: found.sent.len(), repeated: found.repeated, left_out: found.left_out, ..Added::default() };
    added.references = found.blocks.iter().map(|block| block.chars().count()).sum();
    // Replaced rather than merged: what an earlier message that never arrived would have brought is not in the session.
    self.giving = found.sent;
    // The short lines that stand for repeated conversations follow the message like the full ones.
    let mut text = std::iter::once(message.to_string()).chain(found.blocks).chain(found.reminders).collect::<Vec<_>>().join("\n\n");
    if let Some(note) = self.take_withdrawn_note() {
      added.notes += lead(&mut text, note);
    }
    if let Some(note) = self.take_handoff_note() {
      added.joined = lead(&mut text, &note);
    }
    if let Some(note) = self.take_discard_note() {
      added.notes += lead(&mut text, note);
    }
    if let Some(note) = self.take_branch_note() {
      added.notes += lead(&mut text, &note);
    }
    // In front of everything, so that the new assistant reads what happened before what is asked now.
    if let Some(note) = self.carried_note() {
      added.history = lead(&mut text, &note);
    }
    // Kept by the time of the message, which stays its own when conversations are joined.
    let said = self.items.iter().rev().find_map(|item| match item {
      Item::User { at, .. } => Some(*at),
      _ => None,
    });
    if let Some(at) = said {
      if added.worth_telling() {
        self.additions.insert(at, added);
      } else {
        self.additions.remove(&at);
      }
    }
    (text, added)
  }
}
