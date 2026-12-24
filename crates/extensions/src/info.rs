//! What an extension says about itself: the facts the Extensions view shows and the rules the app applies to it.

use crate::{ContractVersion, FIRST_CONTRACT};

/// The description of an extension. Every field is fixed at compile time, so an extension cannot change who it is while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
  /// A plain folder-like name (`notes`, `ai-agent`); the app remembers the choice of the user under it.
  pub id: &'static str,
  pub name: &'static str,
  pub description: &'static str,
  pub publisher: &'static str,
  /// Semantic version (`major.minor.patch`).
  pub version: &'static str,
  /// An icon the app has (`icons/…`).
  pub icon: &'static str,
  /// Whether switching it on or off only takes effect the next time the app starts. An extension needs this when it adds things that
  /// the app registers once at startup, such as commands, menu items and shortcuts.
  pub restart: bool,
  /// Where in the interface it shows, one line each, listed on its page.
  pub contributes: &'static [&'static str],
  /// Only a sketch: listed as "Coming soon" and never switched on.
  pub planned: bool,
  /// The oldest contract that has everything the extension uses.
  pub contract: ContractVersion,
  /// The id the extension had before it was renamed, so that a choice kept under it still counts; empty for none.
  pub formerly: &'static str,
}

impl Info {
  /// An extension with the given identity, switched on and off without a restart and contributing nothing yet.
  pub const fn new(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    publisher: &'static str,
    version: &'static str,
    icon: &'static str,
  ) -> Self {
    Self { id, name, description, publisher, version, icon, restart: false, contributes: &[], planned: false, contract: FIRST_CONTRACT, formerly: "" }
  }

  /// The same extension, which needs a restart of the app to be switched on or off.
  pub const fn restart(mut self) -> Self {
    self.restart = true;
    self
  }

  /// The same extension, with the places in the interface where it shows.
  pub const fn contributes(mut self, places: &'static [&'static str]) -> Self {
    self.contributes = places;
    self
  }

  /// The same extension, which uses something added to the contract in `version`.
  pub const fn requires(mut self, version: ContractVersion) -> Self {
    self.contract = version;
    self
  }

  /// The same extension, which was known under `id` before.
  pub const fn formerly(mut self, id: &'static str) -> Self {
    self.formerly = id;
    self
  }

  /// The same extension, as a sketch that cannot be switched on yet.
  pub const fn planned(mut self) -> Self {
    self.planned = true;
    self
  }
}
