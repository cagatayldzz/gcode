//! Lets an assistant drive the built-in browser and open conversations of its own. The assistant starts the application's executable as a tool server (the Model
//! Context Protocol over its standard streams); that process has no browser of its own and passes every call to the running
//! application over a socket in the data directory, one line each way.

mod chrome;
mod protocol;
#[cfg(unix)]
mod socket;
mod threads;

#[cfg(unix)]
pub use chrome::{host, run_tool, tool_server};
pub use chrome::{is_connected, register_host, run_chrome, CHROME_ARGUMENT, CHROME_SERVER_NAME, EXTENSION_ORIGIN};
pub use protocol::{answer, definitions};
#[cfg(unix)]
pub use socket::{call, serve, Call};
pub use threads::{find_project, is_thread_tool, thread_definitions, LIST_THREADS, READ_THREAD, START_THREAD, THREADS_ARGUMENT, THREADS_SERVER_NAME};

/// The name the tool server is given to the assistant under.
pub const SERVER_NAME: &str = "app_browser";

/// The argument that makes the executable run as the tool server instead of the application.
pub const ARGUMENT: &str = "--browser-tools";

/// Runs as the tool server when the arguments ask for it, until the assistant closes its input; returns whether they did.
pub fn run(mut arguments: impl Iterator<Item = std::ffi::OsString>) -> bool {
  // One executable serves both sets of tools; the argument says which.
  let server = match arguments.nth(1) {
    Some(argument) if argument == ARGUMENT => &protocol::BUILT_IN,
    Some(argument) if argument == THREADS_ARGUMENT => &threads::THREADS,
    _ => return false,
  };
  // Without both there is nobody to talk to; the assistant reports a server that ended.
  #[cfg(unix)]
  if let (Some(socket), Some(conversation)) = (arguments.next(), arguments.next().and_then(|id| id.into_string().ok())) {
    let socket = std::path::PathBuf::from(socket);
    let send = |tool: &str, input: &serde_json::Value| call(&socket, &conversation, tool, input);
    // A broken pipe only means that the assistant is gone.
    let _ = protocol::serve_lines(server, std::io::stdin().lock(), std::io::stdout().lock(), send);
  }
  // Only Unix has the socket, so elsewhere the choice goes unused.
  #[cfg(not(unix))]
  let _ = server;
  true
}
