//! Running an external program the same way everywhere: [`Invocation`] says what to run, [`run`] runs it to its end, and a
//! [`CancelToken`] or a time limit stops it together with everything it started. Never depends on the interface.

mod cancel;
mod invocation;
mod servers;

pub use cancel::{CancelToken, Watch, CANCELLED};
pub use invocation::{own_group, run, Failure, Invocation, Output};
pub use servers::{descendants, listening, parse_folders, parse_sockets, Server};
