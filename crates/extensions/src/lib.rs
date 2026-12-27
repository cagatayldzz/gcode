//! The contract between the app and its extensions. An extension is a Rust crate under `extensions/<id>/` that implements
//! [`Extension`]; the app compiles it in and this crate only describes it ([`Info`]), runs its panel ([`Panel`]) and remembers which
//! extensions the user switched on ([`Enablement`]). Nothing here names a particular extension, and nothing depends on the interface.

mod contract;
mod data;
mod enablement;
mod extension;
mod info;
mod panel;
mod registry;
mod time;
mod view;

pub use contract::{ContractVersion, CONTRACT, FIRST_CONTRACT};
pub use data::{attachment_dir, data_file, is_attachment_name, load, read_data, save, update_data, write_attachment, write_data, MAX_DATA_BYTES};
pub use enablement::Enablement;
pub use extension::{Extension, PanelSpec};
pub use info::Info;
pub use panel::{Board, Capability, Effect, Event, Fields, Host, Panel, Provider, Repository, Task, TaskIo, WriteRefusals, NOT_TRUSTED};
pub use registry::{planned, Registry};
pub use time::{ago, ago_at, now, parse_timestamp};
pub use view::{ButtonStyle, Confirm, Entry, Gap, ItemAction, MenuEntry, Moment, Node, Post, TextStyle, Tone, View};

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
