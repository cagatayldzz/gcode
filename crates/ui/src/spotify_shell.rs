//! What the app hands to the Spotify extension, which cannot depend on this crate: texts, theme, shared fields and the Keychain.

use crate::{
  components::{scrolling_row, soft_input},
  strings::{tr, trf},
  theme::{colors, surface, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::{AnyElement, App, Div, ScrollHandle};
use std::sync::Arc;
use ws_hosting::{KeychainStore, TokenStore as _};
use ws_spotify::{Look, Shell, Vault};

/// The Keychain key of the sign-in.
const KEY: &str = "spotify";

/// The sign-in as an item of the profile's Keychain.
struct Keychain(KeychainStore);

impl Vault for Keychain {
  /// Reads the item.
  fn read(&self) -> Option<String> {
    self.0.get(KEY)
  }

  /// Replaces the item.
  fn write(&self, value: &str) -> Result<(), String> {
    self.0.set(KEY, value)
  }
}

/// Where the player of a profile keeps its sign-in.
pub(crate) fn vault(keychain: KeychainStore) -> Arc<dyn Vault> {
  Arc::new(Keychain(keychain))
}

/// The text of a key in the language in use.
fn text(key: &'static str) -> &'static str {
  tr(key)
}

/// The colors and sizes of the current appearance.
fn look(cx: &App) -> Look {
  let palette = colors(cx);
  Look {
    text_secondary: palette.text_secondary,
    hover: palette.hover,
    surface_alt: palette.surface_alt,
    explorer_selected: palette.explorer_selected,
    rail_surface: surface(palette.rail, cx),
    text: FONT_SIZE,
    small_text: FONT_SIZE_SM,
  }
}

/// The app's vertical scrolling body.
fn scrolling(body: AnyElement, handle: &ScrollHandle, id: &'static str, cx: &App) -> Div {
  scrolling_row(body, handle, id, cx)
}

/// Gives the extension what it needs from the app.
pub(crate) fn install() {
  ws_spotify::install(Shell { tr: text, trf, look, soft_input, scrolling_row: scrolling });
}
