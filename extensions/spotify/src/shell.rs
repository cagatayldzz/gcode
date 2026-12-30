//! What the player takes from the app around it. An extension cannot depend on the interface crate, so the app hands over its texts,
//! its theme and its shared fields once at startup.

use gpui_kit::{
  component::input::{Input, InputState},
  *,
};
use std::{fmt::Display, sync::OnceLock};

/// The colors and text sizes of the app in the current appearance.
#[derive(Clone, Copy)]
pub struct Look {
  /// Secondary text, such as an artist under a title.
  pub text_secondary: Hsla,
  /// Under the pointer, and behind a picture not read yet.
  pub hover: Hsla,
  /// A tile that stands out from the page.
  pub surface_alt: Hsla,
  /// The chosen line of the library.
  pub explorer_selected: Hsla,
  /// The head of a column, already see-through where the window is.
  pub rail_surface: Hsla,
  /// The size of the page's text.
  pub text: Pixels,
  /// The size of secondary text.
  pub small_text: Pixels,
}

/// What the app provides.
pub struct Shell {
  /// The text of a key in the language in use.
  pub tr: fn(&'static str) -> &'static str,
  /// A text with values in it.
  pub trf: fn(&'static str, &[&dyn Display]) -> String,
  /// The colors and sizes in the current appearance.
  pub look: fn(&App) -> Look,
  /// The app's text field.
  pub soft_input: fn(&Entity<InputState>, &App) -> Input,
  /// A scrolling body with the app's scrollbar.
  pub scrolling_row: fn(AnyElement, &ScrollHandle, &'static str, &App) -> Div,
}

/// Where the sign-in is kept: one secret of the app's profile.
pub trait Vault: Send + Sync {
  /// The stored sign-in, if there is one. Called off the interface thread.
  fn read(&self) -> Option<String>;

  /// Replaces the stored sign-in. Called off the interface thread.
  fn write(&self, value: &str) -> Result<(), String>;
}

/// The app around the player, one for the whole process.
static SHELL: OnceLock<Shell> = OnceLock::new();

/// Hands over what the app provides. It must happen before a player is made; later calls change nothing.
pub fn install(shell: Shell) {
  let _ = SHELL.set(shell);
}

/// What the app provided. A player without it is a mistake of the program's startup.
fn shell() -> &'static Shell {
  SHELL.get().expect("the app installs the shell before it makes a player")
}

/// The text of `key` in the language in use.
pub(crate) fn tr(key: &'static str) -> &'static str {
  (shell().tr)(key)
}

/// A text with values in it, in the language in use.
pub(crate) fn trf(key: &'static str, args: &[&dyn Display]) -> String {
  (shell().trf)(key, args)
}

/// The app's colors and text sizes.
pub(crate) fn look(cx: &App) -> Look {
  (shell().look)(cx)
}

/// The app's text field.
pub(crate) fn soft_input(state: &Entity<InputState>, cx: &App) -> Input {
  (shell().soft_input)(state, cx)
}

/// A scrolling body with the app's scrollbar.
pub(crate) fn scrolling_row(body: impl IntoElement, handle: &ScrollHandle, id: &'static str, cx: &App) -> Div {
  (shell().scrolling_row)(body.into_any_element(), handle, id, cx)
}
