//! Lets an assistant work with tabs of the user's own Chrome through the extension. Chrome starts the application's executable as the
//! extension's native messaging host, one per profile, and each listens on its own socket. The assistant's tool server is the
//! executable too: it asks every socket in the folder.

#[cfg(unix)]
mod host;
mod register;
#[cfg(unix)]
mod tools;

#[cfg(unix)]
pub use host::host;
pub use register::{is_connected, register_host};
#[cfg(unix)]
pub use tools::{run_tool, tool_server};

/// The name the Chrome tool server is given to the assistant under.
pub const CHROME_SERVER_NAME: &str = "app_chrome";

/// The argument that makes the executable run as the Chrome tool server.
pub const CHROME_ARGUMENT: &str = "--chrome-tools";

/// What Chrome passes a native host first: the origin of the extension, whose id the key in its manifest fixes.
pub const EXTENSION_ORIGIN: &str = "chrome-extension://pikinenefgjflblbcomdkhlekknjaaoc/";

/// Starts Chrome without bringing it to the front; a running one is left as it is. A failure shows as a profile that never
/// connects, which the tool reports.
///
/// The switch hides the bar Chrome shows while an extension uses its debugger, which would otherwise cover the top of every page
/// the assistant works with. Chrome reads it only when it starts, so one the user opened still shows the bar, and it hides the
/// bar for every extension with the debugger permission, not only this one.
#[cfg(unix)]
fn open_chrome() {
  // Only macOS is offered these tools.
  #[cfg(target_os = "macos")]
  let _ = std::process::Command::new("/usr/bin/open").args(["-g", "-b", "com.google.Chrome", "--args", "--silent-debugger-extension-api"]).status();
}

/// Runs as the Chrome tool server or as the extension's host when the arguments ask for one; returns whether they did. `folder`
/// is where a host puts its socket; the tool server is told it in its arguments.
pub fn run_chrome(mut arguments: impl Iterator<Item = std::ffi::OsString>, folder: &std::path::Path) -> bool {
  let Some(first) = arguments.nth(1) else { return false };
  if first == CHROME_ARGUMENT {
    #[cfg(unix)]
    if let Some(folder) = arguments.next() {
      // A broken pipe only means that the assistant is gone.
      let _ = tool_server(std::path::Path::new(&folder), std::io::stdin().lock(), std::io::stdout().lock(), open_chrome);
    }
    return true;
  }
  if first == EXTENSION_ORIGIN {
    #[cfg(unix)]
    {
      let socket = folder.join(format!("{}.sock", std::process::id()));
      // Chrome reports a host that ends to the extension, which shows why it is not connected.
      if let Err(error) = host(std::io::stdin().lock(), std::io::stdout(), &socket) {
        eprintln!("The Chrome host stopped: {error}");
      }
    }
    #[cfg(not(unix))]
    let _ = folder;
    return true;
  }
  false
}
