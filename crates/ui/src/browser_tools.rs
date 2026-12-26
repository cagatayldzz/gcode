//! The application's end of the browser tools: it listens for the calls of assistants' tool servers (`ws-browser-tools`) and runs
//! each in the window that has the conversation.

use gpui_kit::{App, Global};

/// Runs as the tool server of an assistant when the arguments ask for it; returns whether they did.
pub fn run_browser_tools(arguments: impl Iterator<Item = std::ffi::OsString>) -> bool {
  ws_browser_tools::run(arguments)
}

/// What an assistant needs to start its tool server. Set only while the application listens.
pub(crate) struct BrowserTools {
  executable: std::path::PathBuf,
  socket: std::path::PathBuf,
}

impl Global for BrowserTools {}

impl BrowserTools {
  /// The definition of the tool server for one conversation, as the `mcpServers` object of the assistants has it.
  pub(crate) fn server(&self, conversation: &str) -> serde_json::Value {
    serde_json::json!({
      "command": self.executable.to_string_lossy(),
      "args": [ws_browser_tools::ARGUMENT, self.socket.to_string_lossy(), conversation],
    })
  }
}

/// Lets assistants drive the built-in browser. The executable must call [`run_browser_tools`] first. Without the system's web view
/// there is nothing to drive.
#[cfg(target_os = "macos")]
pub fn enable_browser_tools(cx: &mut App) {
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
    Ok(executable) => cx.set_global(BrowserTools { executable, socket }),
    Err(error) => {
      ws_activity::error("browser", || format!("assistants cannot drive the browser: {error}"));
      return;
    }
  }
  cx.spawn(async move |cx| {
    while let Some(call) = calls.next().await {
      // Each on a task of its own: one that waits for a page does not hold the others back.
      cx.spawn(async move |cx| {
        let outcome = crate::workspace::run_browser_call(&call.conversation, &call.tool, &call.input, cx).await;
        let _ = call.reply.send(outcome);
      })
      .detach();
    }
  })
  .detach();
}

/// There is no web view to drive on this system.
#[cfg(not(target_os = "macos"))]
pub fn enable_browser_tools(_: &mut App) {}
