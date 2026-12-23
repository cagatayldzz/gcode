//! Checks workspace trust and credential grants: deny by default, scoping by project and process, revocation and persistence.

use std::path::{Path, PathBuf};
use ws_storage::{Grant, ProcessKind, Trust};

fn temp_dir(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-trust-{name}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  dir
}

fn grant(secret: &str, project: Option<&str>, process: Option<ProcessKind>) -> Grant {
  Grant { secret: secret.into(), project: project.map(PathBuf::from), process }
}

#[test]
fn everything_is_denied_by_default() {
  let trust = Trust::default();
  assert!(!trust.is_trusted(Path::new("/work/app")));
  assert!(!trust.allows("TOKEN", Path::new("/work/app"), ProcessKind::Shell));
}

#[test]
fn a_grant_needs_a_trusted_project() {
  let mut trust = Trust::default();
  trust.grant(grant("TOKEN", None, None));
  // Granted for every project, but this one is not trusted.
  assert!(!trust.allows("TOKEN", Path::new("/work/app"), ProcessKind::Shell));
  trust.trust(Path::new("/work/app"));
  assert!(trust.allows("TOKEN", Path::new("/work/app"), ProcessKind::Shell));
  assert!(!trust.allows("OTHER", Path::new("/work/app"), ProcessKind::Shell));
}

#[test]
fn grants_are_scoped_by_project_and_process() {
  let mut trust = Trust::default();
  trust.trust(Path::new("/work/a"));
  trust.trust(Path::new("/work/b"));
  trust.grant(grant("TOKEN", Some("/work/a"), Some(ProcessKind::Agent)));
  assert!(trust.allows("TOKEN", Path::new("/work/a"), ProcessKind::Agent));
  assert!(!trust.allows("TOKEN", Path::new("/work/a"), ProcessKind::Shell), "another kind of process");
  assert!(!trust.allows("TOKEN", Path::new("/work/b"), ProcessKind::Agent), "another project");
}

#[test]
fn switching_projects_never_carries_a_grant_over() {
  let mut trust = Trust::default();
  trust.trust(Path::new("/work/a"));
  trust.trust(Path::new("/work/b"));
  trust.grant(grant("TOKEN", Some("/work/a"), None));
  assert!(trust.allows("TOKEN", Path::new("/work/a"), ProcessKind::Script));
  assert!(!trust.allows("TOKEN", Path::new("/work/b"), ProcessKind::Script));
}

#[test]
fn revoking_a_grant_or_trust_takes_the_access_back() {
  let mut trust = Trust::default();
  trust.trust(Path::new("/work/a"));
  trust.grant(grant("TOKEN", None, None));
  trust.grant(grant("PROJECT_ONLY", Some("/work/a"), None));
  trust.revoke(&grant("TOKEN", None, None));
  assert!(!trust.allows("TOKEN", Path::new("/work/a"), ProcessKind::Shell));
  assert!(trust.allows("PROJECT_ONLY", Path::new("/work/a"), ProcessKind::Shell));

  trust.distrust(Path::new("/work/a"));
  assert!(!trust.allows("PROJECT_ONLY", Path::new("/work/a"), ProcessKind::Shell));
  // The grant tied to the project went with its trust, so trusting the project again does not bring it back.
  trust.trust(Path::new("/work/a"));
  assert!(!trust.allows("PROJECT_ONLY", Path::new("/work/a"), ProcessKind::Shell));
}

#[test]
fn a_deleted_or_renamed_secret_does_not_keep_its_access() {
  let mut trust = Trust::default();
  trust.trust(Path::new("/work/a"));
  trust.grant(grant("OLD", None, None));
  trust.rename_secret("OLD", "NEW");
  assert!(trust.allows("NEW", Path::new("/work/a"), ProcessKind::Shell));
  assert!(!trust.allows("OLD", Path::new("/work/a"), ProcessKind::Shell));
  trust.forget_secret("NEW");
  assert!(!trust.allows("NEW", Path::new("/work/a"), ProcessKind::Shell));
}

#[test]
fn trust_is_saved_privately_and_loads_back() {
  let path = temp_dir("roundtrip").join("nested").join("trust.json");
  let mut trust = Trust::default();
  trust.trust(Path::new("/work/a"));
  trust.grant(grant("TOKEN", Some("/work/a"), Some(ProcessKind::Script)));
  trust.grant(grant("ANY", None, None));
  trust.save(&path).unwrap();
  assert_eq!(Trust::load(&path), trust);
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
  }
}

#[test]
fn a_missing_or_damaged_file_trusts_nothing() {
  let dir = temp_dir("damaged");
  assert_eq!(Trust::load(&dir.join("missing.json")), Trust::default());
  std::fs::write(dir.join("bad.json"), "not json").unwrap();
  assert_eq!(Trust::load(&dir.join("bad.json")), Trust::default());
}

/// A grant that names a kind of process this version does not know is dropped rather than widened to every kind.
#[test]
fn an_unknown_process_kind_is_never_widened() {
  let path = temp_dir("unknown-kind").join("trust.json");
  std::fs::write(&path, r#"{"projects": ["/work/a"], "grants": [{"secret": "TOKEN", "process": "drone"}, {"secret": "OK"}]}"#).unwrap();
  let trust = Trust::load(&path);
  assert!(!trust.allows("TOKEN", Path::new("/work/a"), ProcessKind::Shell));
  assert!(trust.allows("OK", Path::new("/work/a"), ProcessKind::Shell));
}

/// Language server approvals given before workspace trust existed become trusted projects, and the old list is emptied.
#[test]
fn old_language_approvals_become_trusted_projects() {
  let dir = tempfile::tempdir().unwrap();
  let project = dir.path().join("app");
  std::fs::create_dir(&project).unwrap();
  let gone = dir.path().join("gone");
  let (preferences_path, trust_path) = (dir.path().join("preferences.json"), dir.path().join("trust.json"));
  let preferences = ws_storage::Preferences { language_projects: vec![project.clone(), gone.clone()], ..Default::default() };
  preferences.save(&preferences_path).unwrap();
  assert_eq!(ws_storage::migrate_language_approvals(&preferences_path, &trust_path).unwrap(), 2);
  let trust = Trust::load(&trust_path);
  // A project that still exists is trusted; one that is gone is not.
  assert!(trust.is_trusted(&project));
  assert!(!trust.is_trusted(&gone));
  assert!(ws_storage::Preferences::load(&preferences_path).language_projects.is_empty());
  // Nothing is left to move the second time, and the trust stays.
  assert_eq!(ws_storage::migrate_language_approvals(&preferences_path, &trust_path).unwrap(), 0);
  assert!(Trust::load(&trust_path).is_trusted(&project));
}

/// When the trust file cannot be written the approvals stay where they were, so the next start tries again.
#[test]
fn a_failed_migration_keeps_the_old_approvals() {
  let dir = tempfile::tempdir().unwrap();
  let project = dir.path().join("app");
  std::fs::create_dir(&project).unwrap();
  let preferences_path = dir.path().join("preferences.json");
  ws_storage::Preferences { language_projects: vec![project.clone()], ..Default::default() }.save(&preferences_path).unwrap();
  // A folder where the trust file should be makes the write fail.
  let trust_path = dir.path().join("trust.json");
  std::fs::create_dir(&trust_path).unwrap();
  assert!(ws_storage::migrate_language_approvals(&preferences_path, &trust_path).is_err());
  assert_eq!(ws_storage::Preferences::load(&preferences_path).language_projects, vec![project]);
}

/// The access list of a project merges its own grants and the grants for every project, and is empty without trust.
#[test]
fn the_access_list_merges_grants_and_needs_trust() {
  let root = Path::new("/work/a");
  let mut trust = Trust::default();
  trust.grant(grant("ZED", None, Some(ProcessKind::Shell)));
  trust.grant(grant("ALPHA", Some("/work/a"), None));
  trust.grant(grant("ALPHA", None, Some(ProcessKind::Agent)));
  trust.grant(grant("OTHER", Some("/work/b"), None));
  assert!(trust.access_for(root).is_empty(), "an untrusted project receives nothing");
  trust.trust(root);
  let access = trust.access_for(root);
  assert_eq!(access.iter().map(|entry| entry.secret.as_str()).collect::<Vec<_>>(), ["ALPHA", "ZED"]);
  assert_eq!(access[0].kinds, ProcessKind::ALL);
  assert!(access[0].project_grant);
  assert_eq!(access[1].kinds, [ProcessKind::Shell]);
  assert!(!access[1].project_grant);
}

#[test]
fn a_grant_written_by_hand_counts_when_the_file_is_read_again() {
  let dir = temp_dir("by-hand");
  let path = dir.join("trust.json");
  std::fs::write(&path, r#"{"projects": ["/work/app"], "grants": []}"#).unwrap();
  assert!(!Trust::load(&path).allows("TOKEN", Path::new("/work/app"), ProcessKind::Shell));
  // Another program adds the grant while the app runs; reading the file again sees it, so no restart is needed.
  std::fs::write(&path, r#"{"projects": ["/work/app"], "grants": [{"secret": "TOKEN", "project": "/work/app", "process": "shell"}]}"#).unwrap();
  let trust = Trust::load(&path);
  assert!(trust.allows("TOKEN", Path::new("/work/app"), ProcessKind::Shell));
  assert!(!trust.allows("TOKEN", Path::new("/work/app"), ProcessKind::Script));
}

/// The confirmation of full access is kept, and goes with the trust of its project.
#[test]
fn full_access_is_confirmed_once_and_forgotten_with_trust() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("trust.json");
  let mut trust = ws_storage::Trust::default();
  trust.trust(std::path::Path::new("/work"));
  trust.confirm_full_access(std::path::Path::new("/work"));
  trust.save(&file).unwrap();
  let mut saved = ws_storage::Trust::load(&file);
  assert!(saved.full_access_confirmed(std::path::Path::new("/work")));
  saved.distrust(std::path::Path::new("/work"));
  assert!(!saved.full_access_confirmed(std::path::Path::new("/work")));
}
