//! The keymap: the keys the app ships with, changed by the user's `keybindings.json`.

use gpui_kit::*;
use ws_storage::{KeyEntry, KeyOverrides};

/// One key of the keymap before it is handed to the window system.
pub struct Bound {
  pub keys: String,
  pub context: Option<String>,
  pub action: Box<dyn Action>,
}

impl Bound {
  /// The same key as plain text, for conflict checks and display.
  pub fn entry(&self) -> KeyEntry {
    KeyEntry { action: self.action.name().to_owned(), keys: self.keys.clone(), context: self.context.clone() }
  }
}

/// The shipped keys with the user's changes applied. A changed command loses every shipped key and gets the new one in each place it
/// worked before; a command with empty keys is left without any. `build` makes an action from its name, which is how a command the app
/// does not bind by default can still get a key.
pub fn apply(defaults: Vec<Bound>, overrides: &KeyOverrides, build: impl Fn(&str) -> Option<Box<dyn Action>>) -> Vec<Bound> {
  let mut keymap = Vec::new();
  let mut places: Vec<(String, Option<String>)> = Vec::new();
  for bound in defaults {
    let name = bound.action.name().to_owned();
    // Where a changed command applied is kept, so its new key works in the same places.
    if overrides.get(&name).is_some() {
      let place = (name, bound.context.clone());
      if !places.contains(&place) {
        places.push(place);
      }
      continue;
    }
    keymap.push(bound);
  }
  for change in overrides.entries.iter().filter(|change| !change.keys.is_empty()) {
    let contexts: Vec<Option<String>> = {
      let own: Vec<_> = places.iter().filter(|(name, _)| *name == change.action).map(|(_, context)| context.clone()).collect();
      if own.is_empty() {
        vec![None]
      } else {
        own
      }
    };
    for context in contexts {
      // A name that no action has any more (a removed command) is skipped rather than failing the whole keymap.
      if let Some(action) = build(&change.action) {
        keymap.push(Bound { keys: change.keys.clone(), context, action });
      }
    }
  }
  keymap
}
