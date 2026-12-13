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
