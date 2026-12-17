//! Automatic backups end to end on scratch folders and an in-memory credential store: the file lands in the destination, secrets are only ever
//! sealed, a missing destination is skipped and remembered, and old automatic backups are pruned.

use std::fs;
use ws_hosting::{
  backup::{scheduled, Environment, Scheduled},
  secrets_backup::{forget_schedule_password, remember_schedule_password, schedule_password},
  MemoryStore, Secrets, TokenStore,
};
use ws_storage::{list_automatic, Archive, BackupSettings, BackupState, SECRETS_SECTION};

/// A data folder with one secret, a destination folder and the stores.
struct Machine {
  data: tempfile::TempDir,
  destination: tempfile::TempDir,
  store: MemoryStore,
  points: MemoryStore,
}

impl Machine {
  /// Builds the machine with the secret `API_KEY`.
  fn new() -> Self {
    let machine = Self {
      data: tempfile::tempdir().unwrap(),
      destination: tempfile::tempdir().unwrap(),
      store: MemoryStore::default(),
      points: MemoryStore::default(),
    };
    fs::write(machine.data.path().join("preferences.json"), r#"{"theme":"dark"}"#).unwrap();
    let mut secrets = Secrets::load(&machine.data.path().join("secrets.json"));
    secrets.set_in(&machine.store, "API_KEY", "", "super-secret-value-42").unwrap();
    machine
  }

  /// The environment at `now`.
  fn env(&self, now: u64) -> Environment<'_> {
    Environment { data_dir: self.data.path().to_path_buf(), home: self.data.path().to_path_buf(), store: &self.store, points: &self.points, now }
  }

  /// The settings that send backups to the destination.
  fn settings(&self) -> BackupSettings {
    BackupSettings { destination: Some(self.destination.path().to_path_buf()), ..BackupSettings::default() }
  }
}

/// A backup without a password leaves the secrets out and says so; with the stored password it seals them, and the value is nowhere in the file.
#[test]
fn secrets_are_sealed_or_left_out_and_never_plain() {
  let machine = Machine::new();
  let plain = match scheduled(&machine.env(1_000_000), &machine.settings(), None) {
    Scheduled::Written(created) => created,
    Scheduled::Skipped(reason) => panic!("{reason}"),
  };
  assert!(plain.secrets.is_none());
  let archive = Archive::read(&plain.path).unwrap();
  assert!(archive.section(SECRETS_SECTION).is_none() && archive.manifest.notes.iter().any(|note| note.to_lowercase().contains("secret")));
  let state = BackupState::load(machine.data.path());
  assert_eq!((state.last_backup, state.last_error.clone()), (Some(1_000_000), None));
  assert!(state.last_size.is_some_and(|size| size > 0) && state.last_destination.is_some());
  let keeper = MemoryStore::default();
  remember_schedule_password(&keeper, "long unusual phrase 9").unwrap();
  let settings = BackupSettings { include_secrets: true, ..machine.settings() };
  let password = schedule_password(&keeper);
  let Scheduled::Written(sealed) = scheduled(&machine.env(2_000_000), &settings, password.as_deref()) else { panic!("not written") };
  assert_eq!(sealed.secrets, Some(1));
  let text = fs::read_to_string(&sealed.path).unwrap();
  assert!(!text.contains("super-secret-value-42") && !text.contains("API_KEY"), "plain text in a synced folder");
  assert!(Archive::parse(&text).unwrap().section(SECRETS_SECTION).is_some());
}

/// Without the stored password the settings that ask for secrets still back up the rest, and a weak password is not kept.
#[test]
fn asking_for_secrets_without_a_password_still_backs_up_the_rest() {
  let machine = Machine::new();
  let settings = BackupSettings { include_secrets: true, ..machine.settings() };
  let Scheduled::Written(created) = scheduled(&machine.env(5), &settings, None) else { panic!("not written") };
  assert!(created.secrets.is_none());
  let keeper = MemoryStore::default();
  assert!(remember_schedule_password(&keeper, "password").is_err() && schedule_password(&keeper).is_none());
  remember_schedule_password(&keeper, "long unusual phrase 9").unwrap();
  forget_schedule_password(&keeper);
  assert!(keeper.get("password").is_none());
}

/// A destination that is not there is skipped without being created; the reason is remembered so the status can show it.
#[test]
fn a_missing_destination_is_skipped_and_remembered() {
  let machine = Machine::new();
  let gone = machine.destination.path().join("unmounted");
  let settings = BackupSettings { destination: Some(gone.clone()), ..BackupSettings::default() };
  let Scheduled::Skipped(reason) = scheduled(&machine.env(7), &settings, None) else { panic!("written") };
  assert!(reason.contains("not available") && !gone.exists());
  let state = BackupState::load(machine.data.path());
  assert_eq!((state.last_attempt, state.last_backup), (Some(7), None));
  assert!(state.last_error.is_some());
  let none = BackupSettings::default();
  assert!(matches!(scheduled(&machine.env(8), &none, None), Scheduled::Skipped(_)));
}

/// Backups pile up only to the retention rules, and a file the app did not make stays.
#[test]
fn old_automatic_backups_are_pruned_and_other_files_stay() {
  let machine = Machine::new();
  fs::write(machine.destination.path().join("notes.txt"), "mine").unwrap();
  let settings = BackupSettings { keep_newest: 2, keep_weekly: 0, keep_monthly: 0, ..machine.settings() };
  for day in 1..=5u64 {
    assert!(matches!(scheduled(&machine.env(day * 86_400), &settings, None), Scheduled::Written(_)));
  }
  let kept = list_automatic(machine.destination.path(), &ws_product::slug());
  assert_eq!(kept.len(), 2);
  assert_eq!(kept[0].1, 5 * 86_400);
  assert!(machine.destination.path().join("notes.txt").exists());
  let state = BackupState::load(machine.data.path());
  assert_eq!(state.last_error, None);
}
