//! Checks how the user's changes are applied to the shipped keys.

use gpui_kit::{actions, Action};
use ws_app::keymap::{apply, Bound};
use ws_storage::KeyOverrides;

actions!(test_keys, [Save, Close]);

fn bound(keys: &str, context: Option<&str>, action: impl Action) -> Bound {
  Bound { keys: keys.into(), context: context.map(str::to_string), action: Box::new(action) }
}

fn build(name: &str) -> Option<Box<dyn Action>> {
  match name {
    "test_keys::Save" => Some(Box::new(Save)),
    "test_keys::Close" => Some(Box::new(Close)),
    _ => None,
  }
}

#[test]
fn a_changed_command_replaces_its_shipped_keys_in_every_place() {
  let shipped = vec![bound("cmd-s", None, Save), bound("cmd-w", None, Close), bound("cmd-shift-s", Some("Editor"), Save)];
  let mut changes = KeyOverrides::default();
  changes.set("test_keys::Save", "cmd-alt-s");
  let keymap = apply(shipped, &changes, build);
  let keys: Vec<_> = keymap.iter().map(|bound| (bound.keys.as_str(), bound.context.as_deref(), bound.action.name())).collect();
  assert_eq!(keys.len(), 3);
  assert!(keys.contains(&("cmd-w", None, "test_keys::Close")));
  assert!(keys.contains(&("cmd-alt-s", None, "test_keys::Save")));
  assert!(keys.contains(&("cmd-alt-s", Some("Editor"), "test_keys::Save")));
}

#[test]
fn empty_keys_unbind_and_unknown_commands_are_ignored() {
  let mut changes = KeyOverrides::default();
  changes.set("test_keys::Close", "");
  changes.set("test_keys::Gone", "cmd-g");
  let keymap = apply(vec![bound("cmd-s", None, Save), bound("cmd-w", None, Close)], &changes, build);
  assert_eq!(keymap.len(), 1);
  assert_eq!(keymap[0].action.name(), "test_keys::Save");
}
