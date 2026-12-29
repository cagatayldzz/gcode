//! One list on the right side: the liked songs, a playlist, an album or a show, with what plays it and its tracks.

use super::{Kind, Read, Section, SpotifyPage};
use crate::{
  spotify::view::{clock, control},
  strings::{tr, trf},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{button::ButtonVariants as _, h_flex, spinner::Spinner, v_flex},
  *,
};
use std::sync::Arc;
use ws_spotify_client::Entry;

impl SpotifyPage {
  /// The list's picture, name and play button, then its tracks.
  pub(super) fn list(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let entry = match &self.section {
      Section::Open(entry) => Some(entry.clone()),
      _ => None,
    };
    // A playlist and an album play as themselves; the liked songs and a show are only the tracks read here.
    let context = entry.as_ref().filter(|entry| matches!(Kind::of(&entry.uri), Kind::Playlist | Kind::Album)).map(|entry| entry.uri.clone());
    let name: SharedString = entry.as_ref().map_or_else(|| tr("spotifyLiked").to_string().into(), |entry| entry.name.clone().into());
    let tracks: Arc<[Entry]> = match &self.tracks {
      Read::Done(tracks) => tracks.as_slice().into(),
      _ => Arc::from([]),
    };
    let play = {
      let (context, tracks) = (context.clone(), tracks.clone());
      control("spotify-play-list", "icons/play.svg", tr("projectActionFormPlay")).primary().on_click(cx.listener(move |this, _, _, cx| {
        match &context {
          // Also when Spotify does not tell the tracks.
          Some(uri) => this.play_uri(uri.clone(), cx),
          None => this.play_tracks(&tracks, 0, cx),
        }
      }))
    };
    let cover = entry.as_ref().map(|entry| self.picture(&entry.cover, false, cx).size_32());
    let names = v_flex()
      .flex_1()
      .min_w_0()
      .child(div().truncate().text_2xl().font_weight(FontWeight::BOLD).child(name))
      .children(entry.as_ref().map(|entry| div().truncate().text_color(palette.text_secondary).child(entry.detail.clone())));
    let heading = h_flex().px_2().gap_3().items_end().children(cover).child(names).child(play);
    let note = |text: String| div().px_2().text_color(palette.text_secondary).child(text).into_any_element();
    let body = match &self.tracks {
      Read::Loading => h_flex().justify_center().child(Spinner::new()).into_any_element(),
      Read::Failed(error) => note(trf("spotifyLoadFailed", &[error])),
      Read::Done(list) if list.is_empty() => note(tr("spotifyEmptyList").to_string()),
      Read::Done(list) => v_flex()
        .children(list.iter().enumerate().map(|(index, track)| {
          let (tracks, context, uri) = (tracks.clone(), context.clone(), track.uri.clone());
          h_flex()
            // The place is part of the id because a list may hold a track twice.
            .id(SharedString::from(format!("spotify-track-{index}-{}", track.uri)))
            .px_2()
            .py_1()
            .gap_3()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(palette.hover))
            .child(div().flex_1().min_w_0().truncate().child(track.name.clone()))
            .child(div().flex_1().min_w_0().truncate().text_color(palette.text_secondary).child(track.detail.clone()))
            .child(div().flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(clock(track.duration_ms)))
            .on_click(cx.listener(move |this, _, _, cx| match &context {
              Some(context) => {
                let (context, uri) = (context.clone(), uri.clone());
                this.play(move |api| api.play_from(&context, &uri), cx);
              }
              None => this.play_tracks(&tracks, index, cx),
            }))
        }))
        .into_any_element(),
    };
    v_flex().p_4().gap_4().child(heading).child(body)
  }
}
