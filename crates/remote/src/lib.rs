//! Lets the paired mobile app follow and continue conversations. The application listens on the local network over TLS with a
//! certificate of its own; the phone learns the certificate's fingerprint and a secret from the pairing link, so that it talks to
//! this computer only and only a paired phone is answered. Every message is one JSON object on a line. A phone that watches a
//! conversation is sent what changes in it instead of asking again.

mod change;
mod identity;
mod pairing;
mod protocol;
mod review;
mod server;
mod signal;

pub use identity::{Identity, DEFAULT_PORT};
pub use pairing::{local_hosts, pairing_link};
pub use protocol::{Call, Decision, Method, CAPABILITIES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION};
pub use review::{Refusal, Review, PREVIEW_LIMIT, REVIEW_LIMIT};
pub use server::Server;
pub use signal::Signal;
