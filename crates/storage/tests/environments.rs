//! Checks per-project environment profiles: validation, switching, limits and the file.

use std::path::Path;
use ws_storage::{Environments, DEFAULT_ENVIRONMENT, MAX_VARIABLES};

#[test]
fn the_active_profile_supplies_the_variables_and_switching_changes_them() {
  let project = Path::new("/work/app");
  let mut environments = Environments::default();
  assert!(environments.active_variables(project).is_empty());
  environments.set(project, DEFAULT_ENVIRONMENT, "API_URL", "http://localhost:3000").unwrap();
  environments.set(project, "staging", "API_URL", "https://staging.example.com").unwrap();
  assert_eq!(environments.active_variables(project), [("API_URL".to_string(), "http://localhost:3000".to_string())]);
  environments.activate(project, "staging").unwrap();
  assert_eq!(environments.active_variables(project)[0].1, "https://staging.example.com");
  // Another project is untouched, and a new profile starts empty.
  assert!(environments.active_variables(Path::new("/work/other")).is_empty());
  environments.activate(project, "fresh").unwrap();
  assert!(environments.active_variables(project).is_empty());
  let (names, active) = environments.profile_names(project);
  assert_eq!((names, active.as_str()), (vec!["default".to_string(), "fresh".to_string(), "staging".to_string()], "fresh"));
  assert!(environments.remove(project, "staging", "API_URL") && !environments.remove(project, "staging", "API_URL"));
}

#[test]
fn names_values_and_sizes_that_cannot_reach_a_program_are_refused() {
  let project = Path::new("/p");
  let mut environments = Environments::default();
  for (name, value) in [("", "x"), ("1A", "x"), ("A-B", "x"), ("A B", "x"), ("A", "line\nbreak"), ("A", "nul\0")] {
    assert!(environments.set(project, "default", name, value).is_err(), "{name:?}={value:?}");
  }
  assert!(environments.set(project, "bad/profile", "A", "x").is_err());
  assert!(environments.activate(project, "").is_err());
  for index in 0..MAX_VARIABLES {
    environments.set(project, "default", &format!("V{index}"), "x").unwrap();
  }
  assert!(environments.set(project, "default", "ONE_MORE", "x").is_err());
  // Changing a variable that exists is not adding one.
  environments.set(project, "default", "V0", "y").unwrap();
}

#[test]
fn environments_survive_a_save_and_a_hand_edited_file_is_cleaned() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("environments.json");
  let project = Path::new("/work/app");
  let mut environments = Environments::default();
  environments.set(project, "staging", "MODE", "staging").unwrap();
  environments.activate(project, "staging").unwrap();
  environments.save(&path).unwrap();
  assert_eq!(Environments::load(&path), environments);

  std::fs::write(
    &path,
    r#"{"schema_version":1,"projects":{"/p":{"active":"../x","profiles":{"ok":{"GOOD":"1","bad name":"2","MULTI":"a\nb","NUM":3},"bad/profile":{"A":"1"}}}}}"#,
  )
  .unwrap();
  let loaded = Environments::load(&path);
  assert_eq!(loaded.projects[Path::new("/p")].active, DEFAULT_ENVIRONMENT);
  assert_eq!(loaded.projects[Path::new("/p")].profiles.len(), 1);
  assert_eq!(loaded.projects[Path::new("/p")].profiles["ok"].len(), 1);
}
