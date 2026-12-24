//! The app's self-update: finds the latest GitHub release for this system, downloads and verifies it, swaps it in and relaunches.
//! On macOS the `.app` bundle is checked by SHA-256, code signature, Gatekeeper and developer team; on Linux and Windows the single
//! executable is trusted by the publisher's signature over the checksum list. Never depends on the interface.

pub mod archive;
mod install;
mod portable;
mod process;
mod release;
mod signature;

pub use install::{
  bundle_of, check_listing, check_team, current_app_bundle, discard, failed_version, install, prepare, previous_app, remove_stale_staging,
  team_identifier, verify_download, Stage, Staged, STALE_AFTER, SWAP_SCRIPT,
};
pub use portable::{previous_executable, roll_back, run_watcher, started_well, swap, verify_portable, WATCH_ARGUMENT};
pub use release::{check, checksum_for, parse_release, platform_of, published_version, repository_slug, Release};
pub use signature::{generate_key, sign, verify_signature, RELEASE_KEY};

use std::fmt;

/// A failed update step with a message that is safe to show to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError(String);

impl UpdateError {
  /// Create an updater diagnostic suitable for display in settings.
  pub(crate) fn new(message: impl Into<String>) -> Self {
    Self(message.into())
  }
}

impl fmt::Display for UpdateError {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.0)
  }
}

impl std::error::Error for UpdateError {}
