//! The application's end of the tools it gives assistants: it listens for the calls of their tool servers (`ws-browser-tools`) and
//! runs each in the window that has the conversation.

use gpui_kit::{App, Global};

/// Runs as the tool server of an assistant when the arguments ask for it; returns whether they did.
pub fn run_browser_tools(arguments: impl Iterator<Item = std::ffi::OsString>) -> bool {
  // Both look at the same arguments: the built-in browser's server, then the Chrome server and the extension's host.
  let arguments: Vec<_> = arguments.collect();
  ws_browser_tools::run(arguments.iter().cloned()) || ws_browser_tools::run_chrome(arguments.into_iter(), &chrome_folder())
}

/// Where the hosts of the Chrome extension put their sockets. Registering the host creates it.
fn chrome_folder() -> std::path::PathBuf {
  ws_storage::data_dir().join("chrome")
}

/// Registers the application as the host of the Chrome extension, so that installing the extension is all the user does.
#[cfg(target_os = "macos")]
fn register_chrome_host(executable: &std::path::Path) {
  // Only an installed release registers itself: a development build, a bare executable or a run on a scratch data directory
  // would take the extension away from the installed app.
  let bundled = executable.to_string_lossy().contains(".app/Contents/MacOS/");
  if cfg!(debug_assertions) || !bundled || ws_product::env_var("DATA_DIR").is_some() {
    return;
  }
  let Some(home) = std::env::var_os("HOME") else { return };
  let chrome = std::path::Path::new(&home).join("Library/Application Support/Google/Chrome");
  let description = format!("{} assistant browser control", ws_product::NAME);
  if let Err(error) = ws_browser_tools::register_host(&chrome, &chrome_folder(), executable, &description) {
    ws_activity::error("browser", || format!("the Chrome extension cannot connect: {error}"));
  }
}

/// What an assistant needs to start its tool server. Set only while the application listens.
pub(crate) struct AppTools {
  executable: std::path::PathBuf,
  socket: std::path::PathBuf,
}

impl Global for AppTools {}

impl AppTools {
  /// The definition of the Chrome tool server, once the user's extension has connected.
  pub(crate) fn chrome_server(&self) -> Option<serde_json::Value> {
    let folder = chrome_folder();
    ws_browser_tools::is_connected(&folder).then(|| {
      serde_json::json!({
        "command": self.executable.to_string_lossy(),
        "args": [ws_browser_tools::CHROME_ARGUMENT, folder.to_string_lossy()],
      })
    })
  }

  /// The definition of the server a conversation opens others with.
  pub(crate) fn thread_server(&self, conversation: &str) -> serde_json::Value {
    serde_json::json!({
      "command": self.executable.to_string_lossy(),
      "args": [ws_browser_tools::THREADS_ARGUMENT, self.socket.to_string_lossy(), conversation],
    })
  }

  /// The definition of the tool server for one conversation, as the `mcpServers` object of the assistants has it.
  pub(crate) fn server(&self, conversation: &str) -> serde_json::Value {
    serde_json::json!({
      "command": self.executable.to_string_lossy(),
      "args": [ws_browser_tools::ARGUMENT, self.socket.to_string_lossy(), conversation],
    })
  }
}

/// Lets assistants drive the built-in browser and open conversations. The executable must call [`run_browser_tools`] first.
#[cfg(unix)]
pub fn enable_app_tools(cx: &mut App) {
  use futures::{channel::mpsc::unbounded, StreamExt as _};

  // A development build listens apart, so that it does not take the calls meant for a release that shares the data folder.
  let name = if cfg!(debug_assertions) { "browser-dev.sock" } else { "browser.sock" };
  let socket = ws_storage::data_dir().join(name);
  let (sender, mut calls) = unbounded();
  let started = std::env::current_exe().and_then(|executable| {
    ws_browser_tools::serve(&socket, move |call| {
      let _ = sender.unbounded_send(call);
    })?;
    Ok(executable)
  });
  match started {
    Ok(executable) => {
      // Done at every start, so that a moved or updated app is found again.
      #[cfg(target_os = "macos")]
      register_chrome_host(&executable);
      cx.set_global(AppTools { executable, socket });
    }
    Err(error) => {
      ws_activity::error("browser", || format!("assistants cannot use the app's tools: {error}"));
      return;
    }
  }
  cx.spawn(async move |cx| {
    while let Some(call) = calls.next().await {
      // Each on a task of its own: one that waits for a page does not hold the others back.
      cx.spawn(async move |cx| {
        // Both sets of tools come over one socket and are told apart by their names.
        let outcome = if ws_browser_tools::is_thread_tool(&call.tool) {
          cx.update(|cx| crate::workspace::run_thread_call(&call.conversation, &call.tool, &call.input, cx))
        } else {
          run_browser_tool(&call, cx).await
        };
        let _ = call.reply.send(outcome);
      })
      .detach();
    }
  })
  .detach();
}

/// Runs a browser tool with the web view of the window that has the conversation.
#[cfg(target_os = "macos")]
async fn run_browser_tool(call: &ws_browser_tools::Call, cx: &mut gpui_kit::AsyncApp) -> Result<String, String> {
  crate::workspace::run_browser_call(&call.conversation, &call.tool, &call.input, cx).await
}

/// Only macOS has the web view these tools drive, so the assistant is told instead of being left to wait.
#[cfg(all(unix, not(target_os = "macos")))]
async fn run_browser_tool(_: &ws_browser_tools::Call, _: &mut gpui_kit::AsyncApp) -> Result<String, String> {
  Err("The built-in browser is only available on macOS.".into())
}

/// There is no socket to listen on here.
#[cfg(not(unix))]
pub fn enable_app_tools(_: &mut App) {}
