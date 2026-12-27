//! Lets the paired mobile app follow and continue conversations. The application listens on the local network over TLS with a
//! certificate of its own; the phone learns the certificate's fingerprint and a secret from the pairing link, so that it talks to
//! this computer only and only a paired phone is answered. Every message is one JSON object on a line. A phone that watches a
//! conversation is sent what changes in it instead of asking again. It can also look at files, the repository, terminals, the
//! usage of the accounts and the settings, all read-only.

// Reading folders, files and repository state for a phone.
mod browse;
mod change;
// The simulators and emulators a phone views and controls.
mod devices;
// What a phone is told about the computer: usage and settings.
mod host_summary;
// Pull requests and workflow runs of a project.
mod hosting;
mod identity;
mod pairing;
// A picture the phone sends with a message.
mod picture;
// Development servers the user shared, and the pipes to them.
mod preview;
mod protocol;
mod review;
mod server;
mod signal;
mod wire;

pub use browse::{file, folder, git_state, BrowseError, FILE_LIMIT, FOLDER_LIMIT};
pub use devices::{Hub, Limits, VIDEO_LIMIT};
pub use host_summary::{
  encoded, limit_windows, AccountUsage, AssistantSettings, AssistantTotals, GeneralSettings, LanguageStatus, LimitState, LimitWindow, ProfileEntry,
  SettingsSummary, Totals, UsageSummary,
};
pub use hosting::hosted;
pub use identity::{Identity, DEFAULT_PORT};
pub use pairing::{local_hosts, pairing_link};
pub use picture::{save_picture, PICTURE_LIMIT};
pub use preview::{Previews, TUNNELS};
pub use protocol::{
  AutomationDraft, Call, Decision, DeviceAction, LineNote, Method, Place, TouchStroke, Verdict, CAPABILITIES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION,
};
pub use review::{Refusal, Review, PREVIEW_LIMIT, REVIEW_LIMIT};
pub use server::Server;
pub use signal::Signal;
pub use wire::{automation, automations, detail, overview, review_of, status_name, summary};
