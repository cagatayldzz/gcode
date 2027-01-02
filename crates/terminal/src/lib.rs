//! A shell session: the PTY, terminal emulation (via `alacritty_terminal`) and
//! key encoding. Nothing here depends on the interface; the UI reads
//! [`Snapshot`]s and writes bytes produced by [`encode_key`].

mod blocks;
mod environment;
#[cfg(unix)]
mod hosted;
mod keys;
mod mouse;
mod palette;
pub mod project_scripts;
mod redact;
mod search;
mod session;
mod shell_integration;
mod snapshot;
mod ssh;

pub use blocks::CommandBlock;
pub use environment::{is_credential_name, withheld_variables, without_credentials};
#[cfg(unix)]
pub use hosted::{keep_hosted_sessions, KeptTerminal, SessionHost};
pub use keys::{dropped_paths, dropped_paths_for, encode_key, paste_bytes, Modifiers};
pub use mouse::{encode_mouse, MouseAction, MouseButton, MouseEvent};
pub use palette::{Palette, Rgb};
pub use redact::redact;
pub use search::{Highlight, Match};
pub use session::{command_name, program_name, InputState, Modes, Session, SessionEvent, SessionOptions, DEFAULT_SCROLLBACK, MAX_SCROLLBACK};
pub use shell_integration::{install_shell_integration, CommandRecord, MAX_COMMANDS};
pub use snapshot::{BlockMark, Cursor, CursorShape, Snapshot, Span, StyledTail};
pub use ssh::{ssh_failure, SshFailure};
