//! The models each installed assistant says it has. The lists are read from the programs themselves, so a new model shows without a
//! change of the app; until they are read, the built-in list of `assets/assistants.json` stands in.

use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
  },
};

pub(crate) use ws_conversation::Found;

/// What is known about the installed assistants.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Catalog {
  /// The models of each assistant, by its id.
  pub models: BTreeMap<String, Vec<Found>>,
  /// The assistants whose program is not installed.
  pub missing: BTreeSet<String>,
}

/// The catalog of the running app. It is process-wide, like the programs it describes.
static CURRENT: Mutex<Option<Catalog>> = Mutex::new(None);

/// How many times the catalog was replaced, so that what is derived from it knows when to be rebuilt.
static REVISION: AtomicU64 = AtomicU64::new(0);

/// The number of the current catalog.
pub(crate) fn revision() -> u64 {
  REVISION.load(Ordering::Acquire)
}

/// The catalog as far as it is known.
pub(crate) fn current() -> Catalog {
  CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone().unwrap_or_default()
}

/// Replaces the catalog.
pub(crate) fn publish(catalog: Catalog) {
  *CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(catalog);
  // Counted after the replacement, so that nothing built from the old catalog carries the new number.
  REVISION.fetch_add(1, Ordering::Release);
}
