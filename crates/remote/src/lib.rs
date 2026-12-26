//! Lets the paired mobile app follow and continue conversations. The application listens on the local network over TLS with a
//! certificate of its own; the phone learns the certificate's fingerprint and a secret from the pairing link, so that it talks to
//! this computer only and only a paired phone is answered. Every message is one JSON object on a line.

mod identity;
mod pairing;
mod protocol;
mod server;

pub use identity::{Identity, DEFAULT_PORT};
pub use pairing::{local_hosts, pairing_link};
pub use protocol::{Call, Decision, Method, PROTOCOL_VERSION};
pub use server::Server;
