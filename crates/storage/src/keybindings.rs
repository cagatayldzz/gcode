//! The keys the user changed (`keybindings.json`), and the rules that make a key text usable: its form, and whether it collides with
//! another command's.

use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
};

/// The modifiers a key text can start with, as the keymap spells them.
const MODIFIERS: [&str; 6] = ["cmd", "ctrl", "alt", "shift", "fn", "secondary"];

/// One command whose keys the user set. Empty `keys` means the command has no key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Override {
  /// The action's name, as the keymap knows it.
  pub action: String,
  pub keys: String,
}

/// One key of the keymap: the command, its keys and where it applies (`None` is everywhere).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyEntry {
  pub action: String,
  pub keys: String,
  pub context: Option<String>,
}

/// The user's changes, in the order they were made.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct KeyOverrides {
  pub entries: Vec<Override>,
}

impl KeyOverrides {
  /// Locate the file shared by every profile.
  pub fn default_path() -> PathBuf {
    crate::data_file(&crate::data_dir(), "keybindings.json")
  }

  /// Reads the changes; a missing or damaged file gives none, and an entry with keys that cannot be used is skipped.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::KEYBINDINGS) else { return Self::default() };
    let entries = root
      .get("bindings")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let action = item.get("action")?.as_str()?.to_owned();
        let keys = item.get("keys")?.as_str()?;
        let keys = if keys.trim().is_empty() { String::new() } else { normalize_keys(keys).ok()? };
        Some(Override { action, keys })
      })
      .collect();
    Self { entries }
  }

  /// Persist the changes.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let bindings: Vec<Value> = self.entries.iter().map(|entry| json!({ "action": entry.action, "keys": entry.keys })).collect();
    crate::write_document(path, &crate::KEYBINDINGS, json!({ "bindings": bindings }))
  }

  /// Sets the keys of a command, replacing an earlier change of it.
  pub fn set(&mut self, action: &str, keys: &str) {
    self.entries.retain(|entry| entry.action != action);
    self.entries.push(Override { action: action.to_owned(), keys: keys.to_owned() });
  }

  /// Takes a command back to its default keys.
  pub fn reset(&mut self, action: &str) {
    self.entries.retain(|entry| entry.action != action);
  }

  /// The change of a command, if there is one.
  pub fn get(&self, action: &str) -> Option<&Override> {
    self.entries.iter().find(|entry| entry.action == action)
  }
}

/// Checks the form of a key text (`cmd-shift-k`, or chords like `cmd-k cmd-c`) and returns it in one spelling: lower case, one space
/// between chords.
pub fn normalize_keys(text: &str) -> Result<String, String> {
  let chords: Vec<&str> = text.split_whitespace().collect();
  if chords.is_empty() {
    return Err("Enter keys, for example cmd-shift-k.".into());
  }
  if chords.len() > 2 {
    return Err("A shortcut has at most two keys pressed one after the other.".into());
  }
  let mut spelled = Vec::new();
  for chord in chords {
    let mut rest = chord.to_lowercase();
    let mut modifiers: Vec<&str> = Vec::new();
    // Modifiers come first; whatever is left is the key itself, which may be a "-".
    while let Some(modifier) =
      MODIFIERS.iter().find(|modifier| rest.strip_prefix(*modifier).is_some_and(|tail| tail.starts_with('-') && tail.len() > 1))
    {
      if modifiers.contains(modifier) {
        return Err(format!("\"{modifier}\" appears twice in {chord}."));
      }
      modifiers.push(modifier);
      rest = rest[modifier.len() + 1..].to_owned();
    }
    if rest.is_empty() || rest.chars().count() > 1 && !rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
      return Err(format!("\"{chord}\" is not a key. Use a letter, a digit or a name like enter, escape or f5."));
    }
    // A key press with no modifier would take the key away from typing.
    if modifiers.is_empty() && rest.chars().count() == 1 {
      return Err(format!("\"{chord}\" needs cmd, ctrl or alt, or it would stop that key from typing."));
    }
    spelled.push(if modifiers.is_empty() { rest } else { format!("{}-{rest}", modifiers.join("-")) });
  }
  Ok(spelled.join(" "))
}

/// Whether two places can both have the keyboard at once: everywhere overlaps every place, and a place overlaps itself.
fn contexts_overlap(a: Option<&str>, b: Option<&str>) -> bool {
  match (a, b) {
    (None, _) | (_, None) => true,
    (Some(a), Some(b)) => a == b,
  }
}

/// The commands that already use these keys where `entry` applies. A key that starts another command's two-key shortcut counts too,
/// because pressing it would wait for the second key instead of running.
pub fn conflicts<'a>(entries: &'a [KeyEntry], entry: &KeyEntry) -> Vec<&'a KeyEntry> {
  if entry.keys.is_empty() {
    return Vec::new();
  }
  let first = |keys: &str| keys.split(' ').next().unwrap_or_default().to_owned();
  entries
    .iter()
    .filter(|other| other.action != entry.action && !other.keys.is_empty())
    .filter(|other| contexts_overlap(other.context.as_deref(), entry.context.as_deref()))
    .filter(|other| {
      let (mine, theirs) = (entry.keys.as_str(), other.keys.as_str());
      mine == theirs
        || (!mine.contains(' ') && theirs.contains(' ') && mine == first(theirs))
        || (mine.contains(' ') && !theirs.contains(' ') && theirs == first(mine))
    })
    .collect()
}
