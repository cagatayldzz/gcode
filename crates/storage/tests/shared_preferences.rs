//! Two copies of the app that are open at once keep each other's changes, and only one of them runs the schedule.

use ws_storage::{Automation, Preferences, PreferencesFile, SchedulerLock};

/// An automation with the id `id`.
fn automation(id: &str) -> Automation {
  Automation { id: id.into(), name: id.into(), ..Default::default() }
}

/// Each copy changes something else, and both changes stay in the file and in both copies.
#[test]
fn changes_of_two_copies_are_merged() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("preferences.json");
  Preferences::default().save(&path).unwrap();
  let (mut release_file, mut release) = PreferencesFile::open(path.clone());
  let (mut debug_file, mut debug) = PreferencesFile::open(path.clone());

  release.auto_save = true;
  release.agents.automations.push(automation("a"));
  release_file.save(&mut release).unwrap();
  debug.code_font_size = 18;
  debug.agents.automations.push(automation("b"));
  debug_file.save(&mut debug).unwrap();
  release_file.refresh(&mut release);

  assert_eq!(release, debug);
  assert_eq!(Preferences::load(&path), debug);
  assert!(debug.auto_save);
  assert_eq!(debug.code_font_size, 18);
  assert_eq!(debug.agents.automations.len(), 2);
}

/// An edit in one copy reaches the other, and saving again there does not undo it.
#[test]
fn a_stale_copy_does_not_undo_an_edit() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("preferences.json");
  let mut first = Preferences::default();
  first.agents.automations.push(automation("a"));
  first.save(&path).unwrap();
  let (mut release_file, mut release) = PreferencesFile::open(path.clone());
  let (mut debug_file, mut debug) = PreferencesFile::open(path.clone());

  release.agents.automations[0].name = "Renamed".into();
  release_file.save(&mut release).unwrap();
  debug_file.save(&mut debug).unwrap();

  assert_eq!(debug.agents.automations[0].name, "Renamed");
  assert_eq!(Preferences::load(&path).agents.automations[0].name, "Renamed");
}

/// A file that cannot be read leaves the settings as they are.
#[test]
fn a_missing_file_does_not_reset_the_settings() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("preferences.json");
  let chosen = Preferences { auto_save: true, ..Default::default() };
  chosen.save(&path).unwrap();
  let (mut file, mut preferences) = PreferencesFile::open(path.clone());
  std::fs::remove_file(&path).unwrap();
  file.refresh(&mut preferences);
  assert!(preferences.auto_save);
}

/// The schedule belongs to one holder at a time and is free again once it lets go.
#[test]
fn only_one_copy_holds_the_schedule() {
  let directory = tempfile::tempdir().unwrap();
  let held = SchedulerLock::try_take(directory.path(), "default").unwrap();
  assert!(held.is_some());
  assert!(SchedulerLock::try_take(directory.path(), "default").unwrap().is_none());
  assert!(SchedulerLock::try_take(directory.path(), "work").unwrap().is_some());
  drop(held);
  assert!(SchedulerLock::try_take(directory.path(), "default").unwrap().is_some());
}
