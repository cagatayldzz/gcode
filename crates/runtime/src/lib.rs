//! Terminals that survive the interface. A session host owns the pseudo-terminals and an emulator of each; clients attach over
//! a socket that only the user can reach, receive the screen as it is and then the output in order. See `docs/session-host.md`.
//! Unix only: Windows has no implementation yet.

#[cfg(unix)]
mod client;
#[cfg(unix)]
mod hosted;
pub mod protocol;
#[cfg(unix)]
mod server;
pub mod snapshot;

#[cfg(unix)]
pub use client::{Attached, Client, Event, Spawn, TerminalInfo};
#[cfg(unix)]
pub use server::{serve, Host, SOCKET_NAME, TOKEN_NAME};
