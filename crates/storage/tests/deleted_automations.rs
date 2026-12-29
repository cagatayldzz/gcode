//! A deleted automation stays deleted, also when a copy of the app that still holds it saves afterwards.

use ws_storage::{Automation, Preferences};

/// Settings holding one automation with the id `a`.
fn with_automation() -> Preferences {
  let mut preferences = Preferences::default();
  preferences.agents.automations.push(Automation { id: "a".into(), name: "Triage".into(), ..Default::default() });
  preferences
}

/// The copy that did not see the deletion saves its older list, which must not restore the automation.
#[test]
fn a_stale_save_does_not_restore_a_deleted_automation() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("preferences.json");
  let stale = with_automation();
  let mut current = stale.clone();
  current.save(&path).unwrap();
  current.agents.delete_automation("a", 10);
  current.save(&path).unwrap();
  stale.save(&path).unwrap();
  let loaded = Preferences::load(&path);
  assert!(loaded.agents.automations.is_empty());
  let history = &loaded.agents.deleted_automations;
  assert_eq!((history.len(), history[0].name.as_str(), history[0].deleted), (1, "Triage", 10));
}

/// An older build writes the automation back and keeps the record it does not know, which reading applies.
#[test]
fn reading_applies_the_record_of_deletions() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("preferences.json");
  let document = r#"{"agents":{"automations":[{"id":"a"},{"id":"b"}],"deleted_automations":[{"id":"a"}]}}"#;
  std::fs::write(&path, document).unwrap();
  let ids: Vec<String> = Preferences::load(&path).agents.automations.into_iter().map(|automation| automation.id).collect();
  assert_eq!(ids, ["b"]);
}
