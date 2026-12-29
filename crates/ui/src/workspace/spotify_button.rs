//! The activity bar button of the Spotify player. It opens the card to its right and closes it again; the music does not stop with it.

use super::*;
use gpui_kit::component::{popover::Popover, Selectable};

/// The rail button as the trigger of a popover, which tells it whether the card is open.
#[derive(IntoElement)]
struct RailTrigger {
  open: bool,
}

impl Selectable for RailTrigger {
  /// The popover marks its trigger while it is open.
  fn selected(mut self, selected: bool) -> Self {
    self.open = selected;
    self
  }

  /// Whether it is marked.
  fn is_selected(&self) -> bool {
    self.open
  }
}

impl RenderOnce for RailTrigger {
  /// The same square button as the rest of the rail; the popover takes the press.
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    let palette = colors(cx);
    activity_tab("spotify-toggle", Icon::empty().path("icons/music.svg"), "Spotify", self.open, &palette, |_, _, _| {})
  }
}

impl Workspace {
  /// The button with its card.
  pub(super) fn render_spotify_button(&self) -> impl IntoElement {
    let (player, content) = (self.spotify.clone(), self.spotify.clone());
    Popover::new("spotify-popover")
      .anchor(Anchor::LeftCenter)
      .trigger(RailTrigger { open: false })
      .on_open_change(move |open, window, cx| player.update(cx, |player, cx| player.set_open(*open, window, cx)))
      .content(move |_, _, _| content.clone())
  }
}
