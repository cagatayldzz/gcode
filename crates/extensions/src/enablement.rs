//! Which extensions the user switched on. The choice is kept in `extensions.json` in the data folder and is shared by every window.
//!
//! An extension that needs a restart ([`Info::restart`]) keeps the state it had when the app started until the app starts again; the
//! choice made since is only kept, so the Extensions view can say that a restart is due.

use crate::{ExtensionError, Info, CONTRACT};
use serde_json::{json, Value};
use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
};

/// The file of the data folder that holds the choice.
const FILE: &str = "extensions.json";

/// The folder of the data folder that the earlier, downloaded extensions were installed in.
const LEGACY_DIR: &str = "extensions";

/// The extensions that are switched on, now and when the app started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Enablement {
  file: PathBuf,
  /// What the user chose; this is what the next start uses.
  chosen: BTreeSet<String>,
  /// What was chosen when the app started; extensions that need a restart follow this.
  started: BTreeSet<String>,
}

impl Enablement {
  /// The choice kept in the data folder of the app.
  pub fn load() -> Self {
    Self::load_from(&ws_storage::data_dir())
  }

  /// The choice kept in `dir`. Extensions that were installed there by earlier versions, and not switched off, are switched on, and their
  /// folders are removed: nothing is installed any more.
  pub fn load_from(dir: &Path) -> Self {
    let file = ws_storage::data_file(dir, FILE);
    let chosen = match ws_storage::read_document(&file, &ws_storage::EXTENSIONS) {
      Some(value) => value.get("enabled").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
      None => Self::migrate(dir, &file),
    };
    Self { file, started: chosen.clone(), chosen }
  }

  /// Reads the extensions of the earlier format, writes the new file and removes the old folders.
  fn migrate(dir: &Path, file: &Path) -> BTreeSet<String> {
    let legacy = dir.join(LEGACY_DIR);
    let Ok(entries) = fs::read_dir(&legacy) else { return BTreeSet::new() };
    let found: BTreeSet<String> = entries
      .flatten()
      .filter(|entry| entry.path().join("manifest.json").is_file() && !entry.path().join("disabled").exists())
      .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
      .collect();
    // The new file is written first, so that a failure while removing the old folders is not repeated as a migration.
    if ws_storage::write_document(file, &ws_storage::EXTENSIONS, json!({ "enabled": found })).is_ok() {
      let _ = fs::remove_dir_all(&legacy);
    }
    found
  }

  /// Whether the user switched the extension on; this is what the next start will use.
  pub fn is_chosen(&self, id: &str) -> bool {
    self.chosen.contains(id)
  }

  /// Whether `choice` holds the extension, under the id it has or the one it had.
  fn holds(choice: &BTreeSet<String>, info: &Info) -> bool {
    choice.contains(info.id) || (!info.formerly.is_empty() && choice.contains(info.formerly))
  }

  /// Like [`Enablement::is_chosen`], which also counts a choice kept under the extension's former id.
  pub fn is_switched_on(&self, info: &Info) -> bool {
    Self::holds(&self.chosen, info)
  }

  /// Whether the extension is running now: its choice when it takes effect at once, what it was at the start when it needs a restart.
  pub fn is_active(&self, info: &Info) -> bool {
    // A choice kept from another version of the app does not start an extension this one cannot serve.
    !info.planned && CONTRACT.supports(info.contract) && if info.restart { Self::holds(&self.started, info) } else { Self::holds(&self.chosen, info) }
  }

  /// Whether the extension is switched on or off in a way that only a restart will apply.
  pub fn restart_due(&self, info: &Info) -> bool {
    info.restart && !info.planned && Self::holds(&self.chosen, info) != Self::holds(&self.started, info)
  }

  /// Switches an extension on or off and keeps the choice.
  pub fn set(&mut self, info: &Info, enabled: bool) -> Result<(), ExtensionError> {
    if info.planned {
      return Err(ExtensionError::new(format!("{} is not available yet.", info.name)));
    }
    // Switching it off stays possible; only switching on needs a contract this app offers.
    if enabled && !CONTRACT.supports(info.contract) {
      return Err(ExtensionError::new(format!("{} needs extension contract {}; this app offers {CONTRACT}.", info.name, info.contract)));
    }
    let mut chosen = self.chosen.clone();
    // The choice is only kept under the id the extension has now.
    chosen.remove(info.formerly);
    if enabled {
      chosen.insert(info.id.to_string());
    } else {
      chosen.remove(info.id);
    }
    ws_storage::write_document(&self.file, &ws_storage::EXTENSIONS, json!({ "enabled": chosen }))
      .map_err(|error| ExtensionError::new(format!("Could not change {}: {error}", info.name)))?;
    self.chosen = chosen;
    Ok(())
  }
}
