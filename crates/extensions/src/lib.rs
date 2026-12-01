//! Extensions: optional features that are not installed until the user installs them. An extension is a package published in this
//! repository: a manifest that says what it is and what it contributes, listed in an index with the SHA-256 of the manifest. The
//! package is a manifest and the extension's own code, a sandboxed script (`script.rs`) that the app runs and draws (`view.rs`) in the
//! places the manifest names; or, for the first extension, a switch for a feature that is in the app. Never depends on the interface.

mod http;
mod index;
mod manifest;
mod script;
mod store;
mod time;
mod view;

pub use index::{fetch_index, index_url, parse_index, repository_slug, Available};
pub use manifest::{is_newer, parse_manifest, ActivityButton, Manifest, PackageFile};
pub use script::{Effect, Host, Script, Update};
pub use store::{
  install, install_from, installed, installed_in, script_source, script_source_in, set_enabled, set_enabled_in, uninstall, uninstall_in, Installed,
};
pub use time::{ago, parse_timestamp};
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

/// The id of the extension that provides the AI agents (Codex and Claude sessions).
pub const AI_AGENT: &str = "ai-agent";
