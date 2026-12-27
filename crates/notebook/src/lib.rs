//! The notes of one project: the saved document and the rules for changing it. Whoever changes the text of a note, or deletes it,
//! names the revision it was looking at, so that a change made meanwhile elsewhere is reported instead of overwritten.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The longest a title is, in characters.
pub const TITLE_LIMIT: usize = 80;

/// One note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
  pub id: String,
  /// The short name of the note, shown in the list.
  #[serde(default)]
  pub title: String,
  /// The description: everything the note says besides its title.
  #[serde(default)]
  pub text: String,
  /// Whether the note stays at the top of the list.
  #[serde(default)]
  pub pinned: bool,
  /// When it was last written, in seconds since 1970.
  pub updated: u64,
}

// What is told about a note.
impl Note {
  /// The name of what the note says now. Pinning is left out: it changes no words, so it never stands in the way of an edit.
  pub fn revision(&self) -> String {
    let mut digest = Sha256::new();
    // The length keeps a title and a text that meet at another place from looking the same.
    digest.update(self.title.len().to_le_bytes());
    digest.update(&self.title);
    digest.update(&self.text);
    digest.finalize().iter().take(12).map(|byte| format!("{byte:02x}")).collect()
  }

  /// Whether nobody has written anything in it.
  pub fn is_blank(&self) -> bool {
    self.title.trim().is_empty() && self.text.trim().is_empty()
  }

  /// The first line of the description that says something, cut short; empty when there is none.
  pub fn preview(&self) -> String {
    let first = self.text.lines().map(str::trim).find(|line| !line.is_empty());
    first.map_or_else(String::new, |line| line.chars().take(TITLE_LIMIT).collect())
  }
}

/// Why a change was not made: the note is not what the writer was looking at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
  /// The note as it is now; `None` when it was deleted.
  pub current: Option<Note>,
}

/// The notes of a project, the most recently written first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notebook {
  pub notes: Vec<Note>,
}

// Reading and writing the saved document.
impl Notebook {
  /// The notes of a saved document; no document is no notes.
  pub fn read(saved: Option<Value>) -> Result<Self, String> {
    let Some(saved) = saved else { return Ok(Self::default()) };
    let mut book: Self = serde_json::from_value(saved).map_err(|error| format!("The saved data is not readable: {error}"))?;
    // Notes kept before titles existed have only text: the first line becomes the title and the rest the description.
    for note in book.notes.iter_mut().filter(|note| note.title.is_empty() && !note.text.is_empty()) {
      let text = std::mem::take(&mut note.text);
      let (first, rest) = text.trim_start().split_once('\n').unwrap_or((text.trim_start(), ""));
      note.title = first.trim().chars().take(TITLE_LIMIT).collect();
      note.text = rest.trim_start_matches('\n').to_string();
    }
    Ok(book)
  }

  /// The document to save.
  pub fn document(&self) -> Result<Value, String> {
    serde_json::to_value(self).map_err(|error| error.to_string())
  }
}

// Looking and changing.
impl Notebook {
  /// The note with this id.
  pub fn get(&self, id: &str) -> Option<&Note> {
    self.notes.iter().find(|note| note.id == id)
  }

  /// The notes whose title or description has `query`: the pinned ones first, then the newest.
  pub fn search(&self, query: &str) -> Vec<&Note> {
    search(&self.notes, query)
  }

  /// Puts a new note at the top. The id has to be one no note has.
  pub fn insert(&mut self, mut note: Note) {
    note.title = note.title.chars().take(TITLE_LIMIT).collect();
    self.notes.insert(0, note);
  }

  /// Writes the words of a note that still has revision `seen`; a note that changed goes to the top. Writing what it already
  /// says succeeds whatever `seen` is, so a request that is sent again after its answer was lost does no harm.
  pub fn edit(&mut self, id: &str, seen: &str, title: &str, text: &str, now: u64) -> Result<Note, Conflict> {
    let Some(at) = self.notes.iter().position(|note| note.id == id) else { return Err(Conflict { current: None }) };
    let title: String = title.chars().take(TITLE_LIMIT).collect();
    let note = &self.notes[at];
    if note.title == title && note.text == text {
      return Ok(note.clone());
    }
    if note.revision() != seen {
      return Err(Conflict { current: Some(note.clone()) });
    }
    let mut note = self.notes.remove(at);
    (note.title, note.text, note.updated) = (title, text.to_string(), now);
    self.notes.insert(0, note.clone());
    Ok(note)
  }

  /// Pins or unpins a note; `None` when there is no such note.
  pub fn pin(&mut self, id: &str, pinned: bool) -> Option<Note> {
    let note = self.notes.iter_mut().find(|note| note.id == id)?;
    note.pinned = pinned;
    Some(note.clone())
  }

  /// Deletes a note that still has revision `seen`. One that is already gone counts as deleted.
  pub fn delete(&mut self, id: &str, seen: &str) -> Result<(), Conflict> {
    let Some(at) = self.notes.iter().position(|note| note.id == id) else { return Ok(()) };
    if self.notes[at].revision() != seen {
      return Err(Conflict { current: Some(self.notes[at].clone()) });
    }
    self.notes.remove(at);
    Ok(())
  }
}

/// The notes of a list whose title or description has `query`: the pinned ones first, each group in the order of the list.
pub fn search<'a>(notes: &'a [Note], query: &str) -> Vec<&'a Note> {
  let query = query.trim().to_lowercase();
  let mut found: Vec<&Note> =
    notes.iter().filter(|note| query.is_empty() || note.title.to_lowercase().contains(&query) || note.text.to_lowercase().contains(&query)).collect();
  // The sort is stable, so the notes keep their order of recency inside each group.
  found.sort_by_key(|note| !note.pinned);
  found
}
