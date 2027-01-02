//! Running an external program the same way everywhere: [`Invocation`] says what to run, [`run`] runs it to its end, and a
//! [`CancelToken`] or a time limit stops it together with everything it started. Never depends on the interface.

mod cancel;
mod invocation;
mod memory;
mod servers;

pub use cancel::{CancelToken, Watch, CANCELLED};
pub use invocation::{hide_console, own_group, run, Failure, Invocation, Output};
pub use memory::{tree_memory, tree_sizes};
pub use servers::{descendants, listening, may_stop, parse_folders, parse_sockets, stop_server, Server};
