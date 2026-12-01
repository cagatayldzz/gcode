//! Checks EditorConfig precedence and falls back to project indentation defaults.

#[path = "../src/editor/indentation.rs"]
mod indentation;

use indentation::FileIndentation;
use std::fs;
use ws_storage::ProjectEditorSettings;

#[test]
fn indentation_follows_editorconfig_rules_for_each_file() {
  let project = tempfile::tempdir().unwrap();
  let root = project.path();
  fs::create_dir(root.join("src")).unwrap();
  fs::write(root.join(".editorconfig"), "root = true\n[*]\nindent_style = space\nindent_size = 4\n[*.{json,yml,yaml}]\nindent_size = 2\n").unwrap();
  fs::write(root.join("src/.editorconfig"), "[*.go]\nindent_style = tab\ntab_width = 8\n[*.txt]\nindent_size = unset\n").unwrap();

  let fallback = ProjectEditorSettings::default();
  for (path, width, hard_tabs) in [
    ("src/main.rs", 4, false),
    ("src/settings.json", 2, false),
    ("src/settings.yml", 2, false),
    ("src/main.go", 8, true),
    ("src/notes.txt", 2, false),
  ] {
    let settings = FileIndentation::read(&root.join(path)).apply(fallback);
    assert_eq!((settings.tab_size, settings.hard_tabs), (width, hard_tabs), "{path}");
  }
}

#[test]
fn project_defaults_apply_when_editorconfig_has_no_indentation_rules() {
  let project = tempfile::tempdir().unwrap();
  fs::write(project.path().join(".editorconfig"), "root = true\n").unwrap();
  let fallback = ProjectEditorSettings { tab_size: 3, hard_tabs: true, ..ProjectEditorSettings::default() };
  assert_eq!(FileIndentation::read(&project.path().join("main.rs")).apply(fallback), fallback);
}
