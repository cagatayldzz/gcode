//! Spotify: all of the player. The account and Web API are in [`client`], the player that keeps the music going in [`Spotify`] and
//! its page in [`SpotifyPage`]. The extension contract has no web view, so the app places these itself while the id [`ID`] is active,
//! and hands over what only it has through [`Shell`] and [`Vault`].

pub mod client;
mod page;
mod player;
mod shell;

use std::sync::Arc;
use ws_extensions::{Extension, Info};

pub use page::SpotifyPage;
pub use player::Spotify;
pub use shell::{install, Look, Shell, Vault};

/// The id of the extension, which switches the player on.
pub const ID: &str = "spotify";

/// The English texts of the extension, which the app adds to its own catalog.
pub const ENGLISH: &str = include_str!("../locales/en.json");

/// The Turkish texts of the extension.
pub const TURKISH: &str = include_str!("../locales/tr.json");

/// What the extension is.
const INFO: Info = Info::new(ID, "Spotify", "Play your Spotify account inside the app, beside your code.", "gcode", "0.2.0", "icons/music.svg")
  .contributes(&["Activity bar: Spotify"]);

/// The extension itself.
struct Switch;

impl Extension for Switch {
  /// What the extension is.
  fn info(&self) -> &Info {
    &INFO
  }
}

/// The extension, for the registry of the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Switch)
}
