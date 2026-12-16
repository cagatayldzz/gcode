//! Checks saving templates and creating a project from one, in temporary folders.

use std::fs;
use ws_storage::{create_from_template, Templates};

#[test]
fn a_project_is_created_without_history_dependencies_or_secrets() {
  let directory = tempfile::tempdir().unwrap();
  let template = directory.path().join("template");
  for file in ["src/main.rs", ".env", ".env.example", ".git/config", "node_modules/x/index.js", "server.key", ".gitignore"] {
    let path = template.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, file).unwrap();
  }
  let destination = directory.path().join("new");
  assert_eq!(create_from_template(&template, &destination).unwrap(), 3);
  assert!(destination.join("src/main.rs").exists() && destination.join(".env.example").exists() && destination.join(".gitignore").exists());
  assert!(!destination.join(".env").exists() && !destination.join(".git").exists() && !destination.join("server.key").exists());
  assert!(create_from_template(&template, &destination).unwrap_err().contains("empty"));
  assert!(create_from_template(&template, &template.join("inside")).unwrap_err().contains("outside"));
  assert!(create_from_template(&directory.path().join("gone"), &directory.path().join("other")).unwrap_err().contains("gone"));
}

#[test]
fn templates_survive_a_save_and_a_name_is_used_once() {
  let directory = tempfile::tempdir().unwrap();
  let file = directory.path().join("templates.json");
  let mut templates = Templates::default();
  templates.add("web", directory.path());
  templates.add("web", &directory.path().join("other"));
  templates.add("cli", directory.path());
  templates.save(&file).unwrap();
  let mut loaded = Templates::load(&file);
  assert_eq!(loaded, templates);
  assert_eq!(loaded.items.len(), 2);
  loaded.remove("cli");
  assert_eq!(loaded.items.len(), 1);
  assert!(Templates::load(&directory.path().join("missing.json")).items.is_empty());
}
