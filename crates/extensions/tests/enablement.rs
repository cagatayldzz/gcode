//! The choice of the user about which extensions are on, and when it takes effect.

use ws_extensions::{Enablement, Info};

const LIVE: Info = Info::new("live", "Live", "Takes effect at once.", "test", "0.1.0", "icons/package.svg");
const RESTART: Info = Info::new("restart", "Restart", "Takes effect after a restart.", "test", "0.1.0", "icons/package.svg").restart();
const SKETCH: Info = Info::new("sketch", "Sketch", "Not built yet.", "test", "0.0.0", "icons/package.svg").planned();

/// Nothing is on after a fresh start.
#[test]
fn nothing_is_on_in_an_empty_data_folder() {
  let dir = tempfile::tempdir().unwrap();
  let enablement = Enablement::load_from(dir.path());
  assert!(!enablement.is_active(&LIVE));
  assert!(!enablement.is_active(&RESTART));
}

/// An extension without a restart rule follows the choice at once, and the choice outlives the process.
#[test]
fn a_live_extension_follows_the_choice_and_keeps_it() {
  let dir = tempfile::tempdir().unwrap();
  let mut enablement = Enablement::load_from(dir.path());
  enablement.set(&LIVE, true).unwrap();
  assert!(enablement.is_active(&LIVE));
  assert!(!enablement.restart_due(&LIVE));
  assert!(Enablement::load_from(dir.path()).is_active(&LIVE));
  enablement.set(&LIVE, false).unwrap();
  assert!(!enablement.is_active(&LIVE));
}

/// An extension that needs a restart keeps its state from the start until the app starts again.
#[test]
fn a_restart_extension_changes_only_after_a_restart() {
  let dir = tempfile::tempdir().unwrap();
  let mut enablement = Enablement::load_from(dir.path());
  enablement.set(&RESTART, true).unwrap();
  assert!(!enablement.is_active(&RESTART));
  assert!(enablement.restart_due(&RESTART));
  let mut restarted = Enablement::load_from(dir.path());
  assert!(restarted.is_active(&RESTART));
  assert!(!restarted.restart_due(&RESTART));
  // Switching it off is due a restart too, and undoing the change before restarting makes the restart unnecessary.
  restarted.set(&RESTART, false).unwrap();
  assert!(restarted.is_active(&RESTART) && restarted.restart_due(&RESTART));
  restarted.set(&RESTART, true).unwrap();
  assert!(!restarted.restart_due(&RESTART));
}

/// A sketch can never be switched on.
#[test]
fn a_planned_extension_cannot_be_switched_on() {
  let dir = tempfile::tempdir().unwrap();
  let mut enablement = Enablement::load_from(dir.path());
  assert!(enablement.set(&SKETCH, true).is_err());
  assert!(!enablement.is_active(&SKETCH));
}

/// Extensions installed by earlier versions stay on, unless they were switched off, and their folders go away.
#[test]
fn extensions_installed_by_earlier_versions_are_switched_on() {
  let dir = tempfile::tempdir().unwrap();
  for (id, disabled) in [("live", false), ("restart", true)] {
    let folder = dir.path().join("extensions").join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), "{}").unwrap();
    if disabled {
      std::fs::write(folder.join("disabled"), "").unwrap();
    }
  }
  let enablement = Enablement::load_from(dir.path());
  assert!(enablement.is_active(&LIVE));
  assert!(!enablement.is_active(&RESTART));
  assert!(!dir.path().join("extensions").exists());
  assert!(Enablement::load_from(dir.path()).is_active(&LIVE));
}

/// A renamed extension stays on for a user who switched it on under its former id, and switching it off forgets both.
#[test]
fn a_renamed_extension_keeps_the_choice() {
  const OLD: Info = Info::new("old", "Old", "Before the rename.", "test", "0.1.0", "icons/package.svg");
  const NEW: Info = Info::new("new", "New", "After the rename.", "test", "0.2.0", "icons/package.svg").formerly("old");
  let dir = tempfile::tempdir().unwrap();
  Enablement::load_from(dir.path()).set(&OLD, true).unwrap();
  let mut enablement = Enablement::load_from(dir.path());
  assert!(enablement.is_active(&NEW) && enablement.is_switched_on(&NEW));
  enablement.set(&NEW, false).unwrap();
  assert!(!Enablement::load_from(dir.path()).is_active(&NEW));
}
