//! The player across the bottom of the page: the track at the left, its buttons and progress in the middle and the volume at the right.

use super::SpotifyPage;
use crate::{
  spotify::view::clock,
  strings::tr,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
    slider::Slider,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};

impl SpotifyPage {
  /// The bar under the library and the content: the track at the left, its buttons and progress in the middle and the volume at the right.
  pub(super) fn player_bar(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let (track, position, cover, ready, error) = {
      let player = self.player.read(cx);
      let track = player.track.as_ref().map(|(track, _)| track.clone());
      (track, player.position_ms(), player.cover.1.clone(), player.device.is_some(), player.error.clone())
    };
    let now = track.as_ref().map(|track| {
      let art = div().size_12().flex_none().rounded_md().overflow_hidden().bg(palette.hover);
      h_flex().gap_2().items_center().child(art.children(cover.map(|cover| img(cover).size_full()))).child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(track.title.clone()))
          .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(track.artist.clone())),
      )
    });
    let middle = match &track {
      Some(track) => {
        let controls = self.player.update(cx, |player, cx| player.controls(track, cx));
        let percent = if track.duration_ms == 0 { 0. } else { position as f32 / track.duration_ms as f32 * 100. };
        let time = |milliseconds: u64| div().flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(clock(milliseconds));
        v_flex().gap_1().child(controls).child(
          h_flex()
            .gap_2()
            .items_center()
            .child(time(position))
            .child(div().flex_1().min_w_0().child(Progress::new("spotify-page-progress").value(percent).xsmall()))
            .child(time(track.duration_ms)),
        )
      }
      None => h_flex().justify_center().items_center().gap_2().map(|row| match ready {
        // With nothing playing, what was on elsewhere can be taken over, or a pasted link played.
        true => {
          let link = self.player.update(cx, |player, cx| player.link_field(cx));
          row
            .child(
              Button::new("spotify-page-play-here")
                .primary()
                .small()
                .label(tr("spotifyPlayHere"))
                .on_click(cx.listener(|this, _, _, cx| this.play(|api| api.play_here(), cx))),
            )
            .child(link.flex_1().min_w_0())
        }
        false if error.is_none() => row.child(Spinner::new()),
        false => row,
      }),
    };
    let volume = h_flex()
      .justify_end()
      .items_center()
      .gap_2()
      .child(Icon::empty().path("icons/volume-2.svg").text_color(palette.text_secondary))
      .child(div().w_24().child(Slider::new(&self.volume)));
    v_flex()
      .flex_none()
      .px_4()
      .py_2()
      .gap_1()
      .child(
        h_flex()
          .gap_4()
          .items_center()
          .child(div().w_1_4().min_w_0().children(now))
          .child(div().flex_1().min_w_0().child(middle))
          .child(div().w_1_4().min_w_0().child(volume)),
      )
      .children(error.map(|error| div().text_size(FONT_SIZE_SM).text_color(cx.theme().danger).child(error)))
  }
}
