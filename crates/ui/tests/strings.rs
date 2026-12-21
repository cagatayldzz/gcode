//! Checks language tags, fallback to English and that no language misses a key.

use ws_ui::strings::{keys, missing, text, Locale};

#[test]
fn tags_pick_a_language_and_unknown_ones_are_english() {
  assert_eq!(Locale::from_tag("tr"), Locale::Turkish);
  assert_eq!(Locale::from_tag("TR-tr"), Locale::Turkish);
  assert_eq!(Locale::from_tag("tr_TR"), Locale::Turkish);
  assert_eq!(Locale::from_tag(""), Locale::English);
  assert_eq!(Locale::from_tag("xx"), Locale::English);
  for locale in Locale::ALL {
    assert_eq!(Locale::from_tag(locale.tag()), locale);
  }
}

#[test]
fn every_language_has_every_text_and_a_missing_one_falls_back() {
  for locale in Locale::ALL {
    assert!(missing(locale).is_empty(), "{locale:?} misses {:?}", missing(locale));
    for key in keys() {
      assert!(!text(locale, key).is_empty() && text(locale, key) != key, "{key} in {locale:?}");
    }
  }
  assert_ne!(text(Locale::Turkish, "welcome.start"), text(Locale::English, "welcome.start"));
  // A key nobody translated shows the key, never an empty label.
  assert_eq!(text(Locale::Turkish, "no.such.key"), "no.such.key");
}

#[test]
fn every_translated_command_title_names_a_palette_command() {
  let known = ws_ui::palette_command_titles();
  for title in ws_ui::strings::translated_command_titles() {
    assert!(known.contains(&title), "{title:?} is translated but no palette command has that title");
  }
  assert_eq!(ws_ui::strings::command_title(ws_ui::strings::Locale::Turkish, "Settings"), "Ayarlar");
  assert_eq!(ws_ui::strings::command_title(ws_ui::strings::Locale::English, "Settings"), "Settings");
  // A command without a translation keeps its English title.
  assert_eq!(ws_ui::strings::command_title(ws_ui::strings::Locale::Turkish, "Add Profile"), "Add Profile");
}
