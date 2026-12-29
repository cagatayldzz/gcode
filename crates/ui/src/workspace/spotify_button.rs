//! The Spotify parts of the workspace: the rail button and the page it opens. The music does not stop when the page is left.

use super::*;
use crate::components::playing_bars;
use crate::spotify::page::SpotifyPage;

impl Workspace {
  /// The rail button, and the mark over its corner while music plays.
  pub(super) fn render_spotify_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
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
        .border_color(palette.rail)
        .child(playing_bars("spotify-playing-bars", theme.primary_foreground))
    });
    let chosen = self.spotify_open && self.composer.is_none() && self.shown_chat.is_none();
    // The command starts at the window's own focus handle, so it arrives wherever the keyboard is.
    let focus = self.focus_handle.clone();
    let button = activity_tab("spotify-view", Icon::empty().path("icons/music.svg"), "Spotify", chosen, &palette, move |_, window, cx| {
      focus.dispatch_action(&crate::ShowSpotify, window, cx)
    });
    div().relative().size_9().flex_none().child(button).children(mark)
  }

  /// Gives the main area to the player's page. Like the other pages of the rail, it is left by choosing another one.
  pub(super) fn show_spotify(&mut self, _: &crate::ShowSpotify, window: &mut Window, cx: &mut Context<Self>) {
    if !crate::extensions::is_active(crate::spotify::EXTENSION, cx) {
      return;
    }
    self.leave_settings();
    self.spotify_open = true;
    let player = self.spotify.clone();
    let page = self.spotify_page.get_or_insert_with(|| cx.new(|cx| SpotifyPage::new(player, window, cx))).clone();
    page.update(cx, |page, cx| page.open(window, cx));
    self.focus_handle.focus(window, cx);
    cx.notify();
  }
}
