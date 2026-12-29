//! The activity bar button of the Spotify player. It opens the card to its right and closes it again; the music does not stop with it.
//! While music plays, the button's corner carries moving bars.

use super::*;
use crate::components::playing_bars;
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
  /// The player at the foot of the list of threads, while the extension is on and a track is known.
  pub(super) fn render_mini_player(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !crate::extensions::is_active(crate::spotify::EXTENSION, cx) {
      return None;
    }
    let collapsed = self.settings.read(cx).preferences.spotify_mini_collapsed;
    let settings = self.settings.clone();
    // The choice is a setting, so it is the same in the next window and at the next start.
    let toggle = move |cx: &mut App| {
      settings.update(cx, |model, cx| {
        model.preferences.spotify_mini_collapsed = !collapsed;
        cx.notify();
      });
    };
    self.spotify.update(cx, |player, cx| player.mini(collapsed, toggle, cx))
  }

  /// The button with its card, and the mark over its corner while music plays.
  pub(super) fn render_spotify_button(&self, cx: &App) -> impl IntoElement {
    let (player, content) = (self.spotify.clone(), self.spotify.clone());
    // Reading the player here makes the window draw again when it reports that playing started or stopped. The mark takes no
    // presses of its own and sits in the corner, like the counts of the other buttons.
    let mark = self.spotify.read(cx).playing().then(|| {
      let theme = cx.theme();
      status_badge(cx)
        .id("spotify-playing")
        .test_support()
        .absolute()
        .top_neg_1p5()
        .right_neg_1p5()
        .bg(theme.primary)
        .border_2()
        .border_color(colors(cx).rail)
        .child(playing_bars("spotify-playing-bars", theme.primary_foreground))
    });
    let popover = Popover::new("spotify-popover")
      .anchor(Anchor::LeftCenter)
      .trigger(RailTrigger { open: false })
      .on_open_change(move |open, window, cx| player.update(cx, |player, cx| player.set_open(*open, window, cx)))
      .content(move |_, _, _| content.clone());
    div().relative().size_9().flex_none().child(popover).children(mark)
  }
}
