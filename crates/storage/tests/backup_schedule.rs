//! The rules of automatic backups: when one is due, which old ones are pruned, when the person is reminded, and that a destination that is
//! missing, full or lost halfway never leaves a partial archive behind. The clock is a number the test sets; every folder is temporary.

use std::{fs, path::Path};
use ws_storage::{
  auto_name, check_destination, create_backup, data_changed_since, due, ensure_space, health, list_automatic, parse_auto_name, prune_automatic,
  prune_plan, reminder_due, write_atomically, BackupSettings, BackupState, Health, Interval, Trigger, RETRY_AFTER_FAILURE,
};

/// One day in seconds.
const DAY: u64 = 86_400;

/// Settings with a destination, so the schedule can run.
fn with_destination() -> BackupSettings {
  BackupSettings { destination: Some("/somewhere".into()), ..BackupSettings::default() }
}

/// An archive of an empty data folder.
fn small_archive() -> ws_storage::Archive {
  let data = tempfile::tempdir().unwrap();
  create_backup(data.path(), data.path(), &[], "1", 1).unwrap().archive
}

/// The settings survive a save and a load, and damaged values are brought into range.
#[test]
fn settings_round_trip_and_are_clamped() {
  let directory = tempfile::tempdir().unwrap();
  assert_eq!(BackupSettings::load(directory.path()), BackupSettings::default());
  let settings = BackupSettings {
    on_quit: true,
    interval: Some(Interval::Daily),
    keep_newest: 3,
    destination: Some("/Volumes/Sync".into()),
    include_secrets: true,
    remind: false,
    last_reminder: Some(9),
    ..BackupSettings::default()
  };
  settings.save(directory.path()).unwrap();
  assert_eq!(BackupSettings::load(directory.path()), settings);
  fs::write(directory.path().join("backup_settings.json"), r#"{"keep_newest":0,"keep_weekly":9999,"stale_days":0,"interval":"hourly"}"#).unwrap();
  let loaded = BackupSettings::load(directory.path());
  assert_eq!((loaded.keep_newest, loaded.keep_weekly, loaded.stale_days, loaded.interval), (1, 52, 1, None));
}

/// Quit, timer and change each follow their own switch; nothing runs without a destination; a failure waits an hour; a burst of changes
/// is debounced.
#[test]
fn a_backup_is_due_by_its_trigger_with_a_fake_clock() {
  let settings = BackupSettings { on_quit: true, after_changes: true, interval: Some(Interval::Daily), ..with_destination() };
  let state = BackupState { last_backup: Some(1_000_000), ..BackupState::default() };
  assert!(!due(&BackupSettings::default(), &state, 9_999_999, Trigger::Timer, true), "no destination, nothing runs");
  assert!(!due(&settings, &state, 1_000_000 + DAY - 1, Trigger::Timer, false));
  assert!(due(&settings, &state, 1_000_000 + DAY, Trigger::Timer, false));
  assert!(
    due(&settings, &state, 1_000_010, Trigger::Quit, true) && !due(&settings, &state, 1_000_010, Trigger::Quit, false),
    "on quit, only when something changed"
  );
  assert!(!due(&settings, &state, 1_000_100, Trigger::Change, true), "a change right after a backup is debounced");
  assert!(due(&settings, &state, 1_000_400, Trigger::Change, true) && !due(&settings, &state, 1_000_400, Trigger::Change, false));
  assert!(due(&settings, &BackupState::default(), 5, Trigger::Timer, false), "the first backup is due at once");
  let failed = BackupState { last_attempt: Some(2_000_000), last_error: Some("offline".into()), ..state };
  assert!(!due(&settings, &failed, 2_000_000 + RETRY_AFTER_FAILURE - 1, Trigger::Timer, true));
  assert!(due(&settings, &failed, 2_000_000 + RETRY_AFTER_FAILURE, Trigger::Timer, true));
}

/// Retention keeps the newest N, one a week and one a month, and nothing else.
#[test]
fn retention_keeps_the_newest_and_one_per_week_and_month() {
  let settings = BackupSettings { keep_newest: 2, keep_weekly: 2, keep_monthly: 2, ..BackupSettings::default() };
  // One backup a day for 100 days; index 0 is the oldest.
  let base = 100 * 7 * DAY;
  let times: Vec<u64> = (0..100).map(|day| base + day * DAY).collect();
  let kept: Vec<usize> = (0..times.len()).filter(|index| !prune_plan(&times, &settings).contains(index)).collect();
  assert!(kept.contains(&99) && kept.contains(&98), "the newest two stay");
  assert!(kept.len() <= 6 && kept.len() >= 3, "newest, weekly and monthly overlap: {kept:?}");
  assert_eq!(prune_plan(&[5], &settings), Vec::<usize>::new(), "a single backup is never pruned");
  let none = BackupSettings { keep_newest: 1, keep_weekly: 0, keep_monthly: 0, ..BackupSettings::default() };
  assert_eq!(prune_plan(&[1, 3, 2], &none), vec![0, 2], "only the newest is kept");
}

/// Only files the app named are listed or removed; other files in the destination stay.
#[test]
fn pruning_touches_only_the_archives_the_app_made() {
  let destination = tempfile::tempdir().unwrap();
  let archive = small_archive();
  for day in 1..=5u64 {
    write_atomically(destination.path(), &auto_name("app", day * DAY), &archive, &|| {}).unwrap();
  }
  fs::write(destination.path().join("holiday-photos.json"), "mine").unwrap();
  fs::write(destination.path().join("app-auto-20200101-000000-1.json"), "a copy with a wrong stamp").unwrap();
  let settings = BackupSettings { keep_newest: 2, keep_weekly: 0, keep_monthly: 0, ..BackupSettings::default() };
  assert_eq!(list_automatic(destination.path(), "app").len(), 5);
  let removed = prune_automatic(destination.path(), "app", &settings).unwrap();
  assert_eq!(removed.len(), 3);
  assert_eq!(list_automatic(destination.path(), "app").len(), 2);
  assert!(destination.path().join("holiday-photos.json").exists() && destination.path().join("app-auto-20200101-000000-1.json").exists());
  assert_eq!(parse_auto_name("app", &auto_name("app", 1234)), Some(1234));
  assert_eq!(parse_auto_name("app", "app-auto-bad.json"), None);
}

/// A missing destination is reported, never created; a file is not a folder; a good one passes and leaves nothing behind.
#[test]
fn a_missing_destination_is_reported_and_never_created() {
  let directory = tempfile::tempdir().unwrap();
  let missing = directory.path().join("Volumes/Backup");
  let error = check_destination(&missing).unwrap_err();
  assert!(error.contains("not available"), "{error}");
  assert!(!missing.exists());
  let file = directory.path().join("file");
  fs::write(&file, "x").unwrap();
  assert!(check_destination(&file).unwrap_err().contains("not a folder"));
  assert!(check_destination(directory.path()).is_ok());
  assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1, "the check left no file behind");
}

/// A destination that disappears between the temporary file and the rename leaves nothing; a finished archive is never half written.
#[test]
fn a_destination_lost_halfway_leaves_no_partial_archive() {
  let root = tempfile::tempdir().unwrap();
  let destination = root.path().join("sync");
  fs::create_dir(&destination).unwrap();
  let archive = small_archive();
  let lost = destination.clone();
  let result = write_atomically(&destination, "one.json", &archive, &|| fs::remove_dir_all(&lost).unwrap());
  assert!(result.is_err() && !destination.exists());
  // A folder that is there shows the file only once it is complete.
  fs::create_dir(&destination).unwrap();
  let watching = destination.clone();
  write_atomically(&destination, "two.json", &archive, &|| {
    let names: Vec<String> = fs::read_dir(&watching).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|name| name.starts_with('.')), "only the hidden temporary file exists before the rename: {names:?}");
  })
  .unwrap();
  let names: Vec<String> = fs::read_dir(&destination).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
  assert_eq!(names, vec!["two.json".to_owned()]);
  assert!(ws_storage::Archive::read(&destination.join("two.json")).unwrap().verify().is_ok());
}

/// A write that fails (the folder is read-only, which a full disk also looks like) reports an error and removes its temporary file.
#[cfg(unix)]
#[test]
fn a_write_that_fails_removes_its_temporary_file() {
  use std::os::unix::fs::PermissionsExt;
  let destination = tempfile::tempdir().unwrap();
  fs::set_permissions(destination.path(), fs::Permissions::from_mode(0o500)).unwrap();
  // A user who may write anyway (root) cannot show the failure.
  if fs::write(destination.path().join("probe"), "x").is_ok() {
    fs::set_permissions(destination.path(), fs::Permissions::from_mode(0o700)).unwrap();
    return;
  }
  assert!(check_destination(destination.path()).is_err());
  assert!(write_atomically(destination.path(), "a.json", &small_archive(), &|| {}).is_err());
  fs::set_permissions(destination.path(), fs::Permissions::from_mode(0o700)).unwrap();
  assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
}

/// The reminder shows once per period, never when switched off, and the health says what the status bar shows.
#[test]
fn the_reminder_is_quiet_and_follows_a_fake_clock() {
  let mut settings = BackupSettings { stale_days: 14, ..with_destination() };
  let none = BackupState::default();
  assert!(!reminder_due(&settings, &none, 100 * DAY, false), "nothing to lose yet");
  assert_eq!(health(&settings, &none, 100 * DAY, false), Health::Fine);
  assert!(reminder_due(&settings, &none, 100 * DAY, true), "the first secret and no backup");
  assert_eq!(health(&settings, &none, 100 * DAY, true), Health::Missing);
  settings.last_reminder = Some(100 * DAY);
  assert!(!reminder_due(&settings, &none, 100 * DAY + 13 * DAY, true), "one reminder per period");
  assert!(reminder_due(&settings, &none, 100 * DAY + 14 * DAY, true));
  settings.remind = false;
  assert!(!reminder_due(&settings, &none, 500 * DAY, true), "do not remind me");
  settings.remind = true;
  settings.last_reminder = None;
  let recent = BackupState { last_backup: Some(100 * DAY), ..BackupState::default() };
  assert!(!reminder_due(&settings, &recent, 100 * DAY + 13 * DAY, true));
  assert_eq!(health(&settings, &recent, 100 * DAY + 20 * DAY, true), Health::Stale(20));
  assert!(reminder_due(&settings, &recent, 100 * DAY + 20 * DAY, true));
  let failed = BackupState { last_error: Some("offline".into()), ..recent };
  assert_eq!(health(&settings, &failed, 100 * DAY + 20 * DAY, true), Health::Failed("offline".into()));
  assert!(!reminder_due(&settings, &failed, 100 * DAY + 20 * DAY, true), "a failure is shown in the status bar, not as a reminder");
}

/// Changes are noticed in the documents of the data folder and of a profile, and not in the backup files themselves.
#[test]
fn changes_since_the_last_backup_are_noticed() {
  let data = tempfile::tempdir().unwrap();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
  assert!(!data_changed_since(data.path(), now + 10));
  fs::write(data.path().join("keybindings.json"), "{}").unwrap();
  assert!(data_changed_since(data.path(), now - 10) && !data_changed_since(data.path(), now + 100));
  let profile = tempfile::tempdir().unwrap();
  let folder: &Path = profile.path();
  fs::create_dir_all(folder.join("profiles/work")).unwrap();
  fs::write(folder.join("profiles/work/projects.json"), "{}").unwrap();
  assert!(data_changed_since(folder, now - 10));
  let state_only = tempfile::tempdir().unwrap();
  BackupState::default().save(state_only.path()).unwrap();
  assert!(!data_changed_since(state_only.path(), 0), "the state file is not a change");
}

/// A destination without room for the backup is reported before the write, with what is needed and what is free.
#[test]
fn a_full_destination_is_reported_before_writing() {
  let destination = tempfile::tempdir().unwrap();
  assert!(ensure_space(destination.path(), 1024).is_ok());
  let error = ensure_space(destination.path(), u64::MAX / 2).unwrap_err();
  assert!(error.contains("free") && error.contains("needs"), "{error}");
  assert!(ensure_space(&destination.path().join("missing"), 1).is_err());
}
