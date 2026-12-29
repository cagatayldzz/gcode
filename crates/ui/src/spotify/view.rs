//! The parts of the player that act on it: signing in, the playback buttons and the field for a pasted link.

use super::Spotify;
use crate::{
  components::soft_input,
  strings::tr,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    label::Label,
    spinner::Spinner,
    v_flex, Icon, Selectable as _, Sizable as _,
  },
  *,
};
use ws_spotify_client::{Track, REDIRECT_URI};

/// Where the user registers their own Spotify app.
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

/// `m:ss`, the way a player writes a time.
pub(super) fn clock(milliseconds: u64) -> String {
  let seconds = milliseconds / 1000;
  format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// A button that is only an icon, named by its tooltip.
pub(super) fn control(id: &'static str, icon: &'static str, tooltip: &str) -> Button {
  Button::new(id).ghost().small().icon(Icon::empty().path(icon)).tooltip(tooltip.to_string())
}

impl Spotify {
  /// The steps of registering an app and the field its client id goes into.
  pub(super) fn setup(&self, cx: &mut Context<Self>) -> Div {
    let muted = colors(cx).text_secondary;
    let step = |text: String| Label::new(text).text_size(FONT_SIZE_SM).text_color(muted);
    v_flex()
      .gap_2()
      .child(Label::new(tr("spotifyConnectTitle")).font_weight(FontWeight::SEMIBOLD))
      .child(step(tr("spotifyStepApp").to_string()))
      // The Kit's copy button, as everywhere else in the app: it shows a check mark once the address is copied.
      .child(
        h_flex()
          .gap_1()
          .items_center()
          .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).child(REDIRECT_URI))
          .child(Clipboard::new("spotify-copy-redirect").value(REDIRECT_URI).tooltip(tr("spotifyCopyAddress"))),
      )
      .child(Button::new("spotify-dashboard").small().label(tr("spotifyOpenDashboard")).on_click(|_, _, cx| cx.open_url(DASHBOARD)))
      .child(step(tr("spotifyStepId").to_string()))
      .child(soft_input(&self.client_id, cx))
      .child(
        Button::new("spotify-connect")
          .primary()
          .small()
          .label(tr("connectAccountConnect"))
          .on_click(cx.listener(|this, _, window, cx| this.sign_in(window, cx))),
      )
  }

  /// Shuffle, the track buttons and repeat.
  pub(super) fn controls(&self, track: &Track, cx: &mut Context<Self>) -> Div {
    let (icon, tooltip) = if track.playing { ("icons/pause.svg", tr("debugPanelPause")) } else { ("icons/play.svg", tr("projectActionFormPlay")) };
    let repeat = if track.repeat == 2 { "icons/repeat-1.svg" } else { "icons/repeat.svg" };
    h_flex()
      .justify_center()
      .gap_2()
      .child(
        control("spotify-shuffle", "icons/shuffle.svg", tr("spotifyShuffle"))
          .selected(track.shuffle)
          .on_click(cx.listener(|this, _, _, cx| this.toggle_shuffle(cx))),
      )
      .child(
        control("spotify-previous", "icons/skip-back.svg", tr("spotifyPreviousTrack"))
          .on_click(cx.listener(|this, _, _, _| this.control("previous"))),
      )
      .child(control("spotify-toggle-play", icon, tooltip).on_click(cx.listener(|this, _, _, _| this.control("toggle"))))
      .child(control("spotify-next", "icons/skip-forward.svg", tr("spotifyNextTrack")).on_click(cx.listener(|this, _, _, _| this.control("next"))))
      .child(
        control("spotify-repeat", repeat, tr("spotifyRepeat"))
          .selected(track.repeat != 0)
          .on_click(cx.listener(|this, _, _, cx| this.cycle_repeat(cx))),
      )
  }

  /// The field that plays a pasted link.
  pub(super) fn link_field(&self, cx: &mut Context<Self>) -> Div {
    h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(soft_input(&self.link, cx))).child(
      control("spotify-play-link", "icons/play.svg", tr("spotifyPlayLink")).on_click(cx.listener(|this, _, window, cx| this.play_link(window, cx))),
    )
  }

  /// While the browser is open for signing in.
  pub(super) fn waiting(&self, cx: &mut Context<Self>) -> Div {
    v_flex()
      .gap_2()
      .items_center()
      .child(Spinner::new())
      .child(Label::new(tr("spotifyWaiting")).text_size(FONT_SIZE_SM))
      .child(Button::new("spotify-cancel").small().label(tr("commonCancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_sign_in(cx))))
  }
}
