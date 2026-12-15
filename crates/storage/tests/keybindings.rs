//! Checks key texts, conflicts between commands, and the file of changes.

use ws_storage::{conflicts, normalize_keys, KeyEntry, KeyOverrides};

fn entry(action: &str, keys: &str, context: Option<&str>) -> KeyEntry {
  KeyEntry { action: action.into(), keys: keys.into(), context: context.map(str::to_string) }
}

#[test]
fn key_texts_are_checked_and_spelled_one_way() {
  assert_eq!(normalize_keys("  CMD-Shift-K ").unwrap(), "cmd-shift-k");
  assert_eq!(normalize_keys("cmd-k   cmd-c").unwrap(), "cmd-k cmd-c");
  assert_eq!(normalize_keys("cmd--").unwrap(), "cmd--");
  assert_eq!(normalize_keys("f5").unwrap(), "f5");
  assert_eq!(normalize_keys("shift-alt-up").unwrap(), "shift-alt-up");
  for bad in ["", "k", "cmd-cmd-k", "cmd-", "cmd-k cmd-c cmd-d", "cmd-sh!ft"] {
    assert!(normalize_keys(bad).is_err(), "{bad:?} should be refused");
  }
}

#[test]
fn a_key_conflicts_only_where_both_commands_can_run() {
  let keymap = vec![
    entry("Save", "cmd-s", None),
    entry("Comment", "cmd-/", Some("Editor")),
    entry("Chord", "cmd-k cmd-c", Some("Editor")),
    entry("Clear", "cmd-k", Some("Terminal")),
  ];
  // The same keys everywhere collide with a command that has them in one place.
  assert_eq!(conflicts(&keymap, &entry("Other", "cmd-/", None)).len(), 1);
  // Different places do not.
  assert!(conflicts(&keymap, &entry("Other", "cmd-/", Some("Terminal"))).is_empty());
  // A command is not in conflict with itself.
  assert!(conflicts(&keymap, &entry("Save", "cmd-s", None)).is_empty());
  // Starting another command's two-key shortcut would make the first key wait.
  assert_eq!(conflicts(&keymap, &entry("Other", "cmd-k", Some("Editor")))[0].action, "Chord");
  // No keys, no conflict.
  assert!(conflicts(&keymap, &entry("Other", "", None)).is_empty());
}

#[test]
fn changes_survive_a_save_and_unusable_ones_are_skipped() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("keybindings.json");
  let mut changes = KeyOverrides::default();
  changes.set("editor::Save", "cmd-alt-s");
  changes.set("editor::Close", "");
  changes.set("editor::Save", "cmd-shift-s");
  changes.save(&path).unwrap();
  let loaded = KeyOverrides::load(&path);
  assert_eq!(loaded.get("editor::Save").unwrap().keys, "cmd-shift-s");
  assert_eq!(loaded.get("editor::Close").unwrap().keys, "");
  assert_eq!(loaded.entries.len(), 2);

  std::fs::write(&path, r#"{"schema_version":1,"bindings":[{"action":"a","keys":"zzz!"},{"action":"b","keys":"cmd-b"},{"keys":"cmd-c"}]}"#).unwrap();
  let loaded = KeyOverrides::load(&path);
  assert_eq!(loaded.entries.len(), 1);
  assert_eq!(loaded.entries[0].action, "b");
  let mut loaded = loaded;
  loaded.reset("b");
  assert!(loaded.entries.is_empty());
}
