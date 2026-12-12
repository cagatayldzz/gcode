//! Shared extension registry, installer, script sandbox, and view model. Trusted native companions register their own capabilities
//! at the desktop boundary. The runtime does not depend on the interface.

mod data;
mod http;
mod index;
mod manifest;
mod script;
mod store;
mod time;
mod view;

pub use data::{data_file, read_data, write_data, MAX_DATA_BYTES};
pub use index::{fetch_index, index_url, parse_index, repository_slug, Available};
pub use manifest::{is_newer, parse_manifest, ActivityButton, Manifest, PackageFile};
pub use script::{Bindings, Effect, Host, Script, Update};
pub use store::{
  install, install_from, installed, installed_in, script_source, script_source_in, set_enabled, set_enabled_in, uninstall, uninstall_in, Installed,
};
pub use time::{ago, ago_at, now, parse_timestamp};
pub use view::{ButtonStyle, Gap, Node, TextStyle, Tone, View};

use std::fmt;

/// A failed step with a message that is safe to show to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionError(String);

impl ExtensionError {
  /// Wrap a diagnostic that can be displayed by the extension manager.
  pub fn new(message: impl Into<String>) -> Self {
    Self(message.into())
  }
}

impl fmt::Display for ExtensionError {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.0)
  }
}

impl std::error::Error for ExtensionError {}
