//! Debugging through the Debug Adapter Protocol: finding an adapter the user has installed, preparing a test to debug, running
//! the session and keeping the breakpoints. Never depends on the interface.

mod adapters;
mod breakpoints;
mod launch;
mod protocol;
mod session;

pub use adapters::{find_lldb, find_program, Language, DEBUGPY_MISSING, LLDB_MISSING};
pub use breakpoints::Breakpoints;
pub use launch::{prepare, python_launch, rust_launch, test_executable, Launch};
pub use protocol::{read_message, write_message};
pub use session::{Command, Event, Frame, Scope, Session, Variable};
