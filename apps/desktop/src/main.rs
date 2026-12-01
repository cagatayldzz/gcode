//! The desktop executable; the application lives in `ws-app`.

/// Pass control to the application crate, which owns startup and window creation.
fn main() {
  ws_app::run();
}
