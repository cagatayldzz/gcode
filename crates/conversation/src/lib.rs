//! A conversation with an assistant that reads and writes one JSON object per line. Nothing here knows about the interface.

mod process;
mod protocol;
mod transcript;

pub use process::{Process, Start};
pub use protocol::{allow_line, deny_line, interrupt_line, parse, user_line, Event, Limit, Limits, Request};
pub use transcript::{load_all, remove, save, written_in, Conversation, Item, Status};
