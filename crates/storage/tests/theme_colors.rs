//! Checks theme files and how malformed theme settings are handled.

use ws_storage::{export_theme, import_theme, Preferences, ThemeColors};

#[test]
fn a_theme_survives_export_and_import() {
  let colors: ThemeColors = [("dark.background".to_string(), "#101010".to_string()), ("light.text".into(), "#222222".into())].into();
  assert_eq!(import_theme(&export_theme(&colors)).unwrap(), colors);
}

#[test]
fn a_malformed_theme_file_says_what_is_wrong() {
  for (text, part) in [
    ("nope", "not a theme file"),
    ("[]", "not a theme file"),
    (r#"{"sepia":{}}"#, "appearance"),
    (r##"{"dark":{"glow":"#ffffff"}}"##, "glow"),
    (r#"{"dark":{"text":"red"}}"#, "dark.text"),
    (r#"{"dark":{}}"#, "no color"),
  ] {
    assert!(import_theme(text).unwrap_err().contains(part), "{text}");
  }
}

#[test]
fn malformed_theme_settings_are_dropped_when_the_preferences_load() {
  let directory = tempfile::tempdir().unwrap();
  let file = directory.path().join("preferences.json");
  std::fs::write(&file, r##"{"theme":7,"theme_colors":{"dark.text":"#abcdef","dark.glow":"#000000","light.text":"blue","x":1}}"##).unwrap();
  let loaded = Preferences::load(&file);
  assert_eq!(loaded.theme, Preferences::default().theme);
  assert_eq!(loaded.theme_colors.into_iter().collect::<Vec<_>>(), [("dark.text".to_string(), "#abcdef".to_string())]);
}
