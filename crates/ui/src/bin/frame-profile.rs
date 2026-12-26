//! Opens a native window on scratch data and records how its frames are delivered under load; see `docs/frame-delivery.md`.

/// Pass the arguments to the library, which holds the profile.
fn main() {
  ws_ui::frame_profile::run(std::env::args_os().collect::<Vec<_>>());
}
