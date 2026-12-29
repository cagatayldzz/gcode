//! The Spotify parts of the workspace: the rail button that shows and hides the card, and the full page the card grows into. The
//! music does not stop with either.

use super::*;
use crate::components::playing_bars;
use crate::spotify::page::SpotifyPage;

impl Workspace {
  /// The rail button, and the mark over its corner while music plays.
  pub(super) fn render_spotify_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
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
    let selected = self.spotify_open || self.settings.read(cx).preferences.spotify_card;
    let button = activity_tab("spotify-toggle", Icon::empty().path("icons/music.svg"), "Spotify", selected, &palette, move |_, window, cx| {
      workspace.update(cx, |this, cx| this.toggle_spotify_card(window, cx))
    });
    div().relative().size_9().flex_none().child(button).children(mark)
  }

  /// Hides the card that is on screen, or shows it, bringing the side column back when nothing on screen could hold it.
  fn toggle_spotify_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let column = self.navigator_shown() || self.inbox_open || self.automations_open || (!self.full_area_open() && self.sidebar_visible && !self.zen);
    let show = !(column && self.settings.read(cx).preferences.spotify_card);
    self.settings.update(cx, |model, cx| {
      model.preferences.spotify_card = show;
      cx.notify();
    });
    if show {
      // A player that failed to start is tried again when the user asks for the card.
      self.spotify.update(cx, |player, cx| player.retry(window, cx));
      if !column {
        self.show_code(window, cx);
      }
    }
    cx.notify();
  }

  /// Grows the card into the full page, or brings back what was on screen before it.
  pub(super) fn toggle_spotify_page(&mut self, _: &crate::ToggleSpotifyPage, window: &mut Window, cx: &mut Context<Self>) {
    if self.spotify_open {
      self.spotify_open = false;
      // A conversation that was on screen comes back; every other view was left in place.
      if let Some(chat) = self.spotify_return.take().filter(|chat| self.chats.contains(chat)) {
        self.show_chat(&chat, window, cx);
      }
      self.focus_handle.focus(window, cx);
    } else if crate::extensions::is_active(crate::spotify::EXTENSION, cx) {
      let chat = self.shown_chat.clone();
      self.leave_settings();
      self.spotify_return = chat;
      self.spotify_open = true;
      let player = self.spotify.clone();
      let page = self.spotify_page.get_or_insert_with(|| cx.new(|cx| SpotifyPage::new(player, window, cx))).clone();
      page.update(cx, |page, cx| page.open(window, cx));
      self.focus_handle.focus(window, cx);
    }
    cx.notify();
  }
}
