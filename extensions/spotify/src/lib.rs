//! Spotify: the switch of the player in the activity bar. The player itself plays sound in a web view, which the extension contract does
//! not offer, so it is drawn by `ws-ui`, which checks the id `spotify`.

use std::sync::Arc;
use ws_extensions::{Extension, Info};

/// What the extension is.
const INFO: Info =
  Info::new("spotify", "Spotify", "Play your Spotify account inside the app, beside your code.", "gcode", "0.2.0", "icons/music.svg")
    .contributes(&["Activity bar: Spotify"]);

/// The extension itself.
struct Spotify;

impl Extension for Spotify {
  /// What the extension is.
  fn info(&self) -> &Info {
    &INFO
  }
}

/// The extension, for the registry of the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Spotify)
}
