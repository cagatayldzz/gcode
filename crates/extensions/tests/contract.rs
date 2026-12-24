//! The compatibility rule of the contract version, and what happens to an extension that needs a contract the app does not offer.

use ws_extensions::{ContractVersion, Enablement, Info, CONTRACT, FIRST_CONTRACT};

const BASELINE: Info = Info::new("baseline", "Baseline", "Needs the first contract.", "test", "0.1.0", "icons/package.svg");
const NEWER: Info = Info::new("newer", "Newer", "Needs an addition this app lacks.", "test", "0.1.0", "icons/package.svg")
  .requires(ContractVersion::new(CONTRACT.major, CONTRACT.minor + 1));
const OTHER: Info = Info::new("other", "Other", "Needs another major version.", "test", "0.1.0", "icons/package.svg")
  .requires(ContractVersion::new(CONTRACT.major + 1, 0));

/// Only the same major version with at most the offered minor is supported.
#[test]
fn a_version_supports_older_minors_of_the_same_major() {
  let app = ContractVersion::new(2, 3);
  assert!(app.supports(ContractVersion::new(2, 0)));
  assert!(app.supports(ContractVersion::new(2, 3)));
  assert!(!app.supports(ContractVersion::new(2, 4)));
  assert!(!app.supports(ContractVersion::new(1, 0)));
  assert!(!app.supports(ContractVersion::new(3, 0)));
  assert_eq!(app.to_string(), "2.3");
}

/// An extension that says nothing needs the first contract.
#[test]
fn an_extension_needs_the_first_contract_by_default() {
  assert_eq!(BASELINE.contract, FIRST_CONTRACT);
  assert!(CONTRACT.supports(BASELINE.contract));
}

/// An extension the app cannot serve is never switched on, even when the stored choice says so.
#[test]
fn an_extension_for_another_contract_stays_off() {
  let dir = tempfile::tempdir().unwrap();
  let mut enablement = Enablement::load_from(dir.path());
  for info in [NEWER, OTHER] {
    let error = enablement.set(&info, true).unwrap_err();
    assert!(error.to_string().contains("extension contract"), "{error}");
  }
  std::fs::write(dir.path().join("extensions.json"), r#"{"enabled": ["newer", "baseline"]}"#).unwrap();
  let restarted = Enablement::load_from(dir.path());
  assert!(restarted.is_active(&BASELINE));
  assert!(!restarted.is_active(&NEWER));
}
