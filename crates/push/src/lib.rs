//! Remote notifications for paired phones. Only a sender holding the app team's key can use Apple's push service, and that key
//! is never part of an app, so three parties take part: the phone hands its delivery token to the computer over the paired
//! connection ([`Hub`]), the computer asks a sender it was told about to deliver ([`Link`]), and the sender ([`sender`]) signs
//! and passes it on. What passes through the sender names no conversation, project or text.

// Signing and building the requests to Apple's push service.
pub mod apns;
// What the computer keeps and decides.
mod host;
// The computer's connection to its sender.
mod link;
// The sender: its leases and its HTTP interface.
pub mod sender;
pub mod server;
// What the computer and the sender say to each other.
mod wire;

pub use host::{Hub, Job, Registration, Target, Work, PUSH_DEVICES_FILE};
pub use link::{Config, Link, PUSH_CONFIG_FILE};
pub use wire::{event_id, Environment, Failure, Kind, LeaseRequest, Message};
