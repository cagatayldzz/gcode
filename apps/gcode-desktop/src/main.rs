//! The desktop executable; the application lives in `ws-app`.
// A released build is a window program on Windows, which otherwise opens a console window beside the app's own. A development
// build keeps the console for its messages.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

/// Pass control to the application crate, which owns startup and window creation.
fn main() {
  ws_app::run();
}
