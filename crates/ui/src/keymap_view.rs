//! The keys of every command as the app started with them, kept so a dialog can list them and check a change for conflicts.

use gpui_kit::*;
use ws_storage::KeyEntry;

/// The keymap in force, published by the app at startup.
#[derive(Default)]
pub(crate) struct Keymap(pub Vec<KeyEntry>);

impl Global for Keymap {}

/// Keeps the keymap the app built, for the shortcuts dialog.
pub fn publish_keymap(entries: Vec<KeyEntry>, cx: &mut App) {
  cx.set_global(Keymap(entries));
}

/// "workspace::SaveFile" read as "Save File".
pub fn command_label(action: &str) -> String {
  let name = action.rsplit("::").next().unwrap_or(action);
  let mut label = String::new();
  for (index, character) in name.chars().enumerate() {
    if index > 0 && character.is_uppercase() {
      label.push(' ');
    }
    label.push(character);
  }
  // The name read from the action is the command's English title, so it is translated like one.
  crate::strings::tr(&label).to_string()
}
