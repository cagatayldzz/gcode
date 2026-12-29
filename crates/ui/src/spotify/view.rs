//! The card of the player: what plays and its controls, or the way to sign in. Also the smaller player under the list of threads.

use super::{Account, Spotify};
use crate::{
  components::soft_input,
  strings::tr,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    label::Label,
    popover::Popover,
    progress::Progress,
    separator::Separator,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Selectable as _, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use ws_spotify_client::{web_address, Track, REDIRECT_URI};

/// Where the user registers their own Spotify app.
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

/// `m:ss`, the way a player writes a time.
fn clock(milliseconds: u64) -> String {
  let seconds = milliseconds / 1000;
  format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// A button that is only an icon, named by its tooltip.
fn control(id: &'static str, icon: &'static str, tooltip: &str) -> Button {
  Button::new(id).ghost().small().icon(Icon::empty().path(icon)).tooltip(tooltip.to_string())
}

impl Spotify {
  /// The steps of registering an app and the field its client id goes into.
  fn setup(&self, cx: &mut Context<Self>) -> Div {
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

  /// The cover, the names and the button that shows the rest.
  fn heading(&self, track: Option<&Track>, cx: &mut Context<Self>) -> Div {
    let muted = colors(cx).text_secondary;
    let cover = div().size_12().flex_none().rounded_md().overflow_hidden().bg(colors(cx).hover);
    let cover = match &self.cover.1 {
      Some(image) if track.is_some() => cover.child(img(image.clone()).size_full()),
      _ => cover.flex().items_center().justify_center().child(Icon::empty().path("icons/music.svg").text_color(muted)),
    };
    let names = match track {
      Some(track) => v_flex()
        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(track.title.clone()))
        .child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(track.artist.clone()))
        .child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(track.album.clone())),
      None => v_flex()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(tr("spotifyNothingPlaying")))
        .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(tr("spotifyNothingPlayingHint"))),
    };
    let chevron = if self.expanded { "icons/chevron-up.svg" } else { "icons/chevron-down.svg" };
    h_flex().gap_3().items_center().child(cover).child(names.flex_1().min_w_0()).child(control("spotify-more", chevron, tr("commonMore")).on_click(
      cx.listener(|this, _, _, cx| {
        this.expanded = !this.expanded;
        cx.notify();
      }),
    ))
  }

  /// The progress bar with the times under it.
  fn progress(&self, track: &Track, cx: &mut Context<Self>) -> Div {
    let position = self.position_ms();
    let percent = if track.duration_ms == 0 { 0. } else { position as f32 / track.duration_ms as f32 * 100. };
    v_flex().gap_1().child(Progress::new("spotify-progress").value(percent).xsmall()).child(
      h_flex().justify_between().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(clock(position)).child(clock(track.duration_ms)),
    )
  }

  /// Shuffle, the track buttons and repeat.
  fn controls(&self, track: &Track, cx: &mut Context<Self>) -> Div {
    let (icon, tooltip) = if track.playing { ("icons/pause.svg", tr("debugPanelPause")) } else { ("icons/play.svg", tr("projectActionFormPlay")) };
    let repeat = if track.repeat == 2 { "icons/repeat-1.svg" } else { "icons/repeat.svg" };
    h_flex()
      .justify_center()
      .gap_3()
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
  fn link_field(&self, cx: &mut Context<Self>) -> Div {
    h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(soft_input(&self.link, cx))).child(
      control("spotify-play-link", "icons/play.svg", tr("spotifyPlayLink")).on_click(cx.listener(|this, _, window, cx| this.play_link(window, cx))),
    )
  }

  /// Volume, the track's link and signing out.
  fn more(&self, track: Option<&Track>, cx: &mut Context<Self>) -> Div {
    let address = track.and_then(|track| web_address(&track.uri));
    v_flex()
      .gap_2()
      .child(Separator::horizontal())
      .child(
        h_flex()
          .justify_center()
          .items_center()
          .gap_2()
          .child(
            control("spotify-volume-down", "icons/volume-1.svg", tr("spotifyVolumeDown"))
              .on_click(cx.listener(|this, _, _, cx| this.change_volume(false, cx))),
          )
          .child(div().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(format!("{}%", self.volume)))
          .child(
            control("spotify-volume-up", "icons/volume-2.svg", tr("spotifyVolumeUp"))
              .on_click(cx.listener(|this, _, _, cx| this.change_volume(true, cx))),
          )
          .when_some(address, |row, address| {
            row.child(control("spotify-copy-link", "icons/link.svg", tr("viewCopyLink")).on_click(move |_, _, cx| {
              cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
            }))
          }),
      )
      // With nothing playing the field is already above.
      .when(track.is_some(), |column| column.child(self.link_field(cx)))
      .child(Button::new("spotify-sign-out").ghost().small().label(tr("spotifyDisconnect")).on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))))
  }

  /// The player under the list of threads, or nothing while no track is known. Collapsed it is one row; otherwise it has the cover,
  /// the progress and the track buttons. Everything else stays on the card, which the last button opens.
  pub(crate) fn mini(&self, collapsed: bool, toggle: impl Fn(&mut App) + 'static, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (track, _) = self.track.as_ref()?;
    let muted = colors(cx).text_secondary;
    let (icon, tooltip) = if track.playing { ("icons/pause.svg", tr("debugPanelPause")) } else { ("icons/play.svg", tr("projectActionFormPlay")) };
    let play = control("spotify-mini-play", icon, tooltip).xsmall().on_click(cx.listener(|this, _, _, _| this.control("toggle")));
    let (chevron, fold) = if collapsed { ("icons/chevron-up.svg", tr("spotifyExpand")) } else { ("icons/chevron-down.svg", tr("spotifyMinimize")) };
    let fold = control("spotify-mini-fold", chevron, fold).xsmall().on_click(move |_, _, cx| toggle(cx));
    let frame = v_flex().id("spotify-mini").test_support().flex_none().px_3().py_2().gap_2().border_t_1().border_color(colors(cx).border);
    let title = div().truncate().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).child(track.title.clone());
    if collapsed {
      let row = h_flex().gap_2().items_center().child(div().flex_1().min_w_0().child(title)).child(play).child(fold);
      return Some(frame.child(row).into_any_element());
    }
    let cover = div().size_9().flex_none().rounded_md().overflow_hidden().bg(colors(cx).hover);
    let cover = match &self.cover.1 {
      Some(image) => cover.child(img(image.clone()).size_full()),
      None => cover.flex().items_center().justify_center().child(Icon::empty().path("icons/music.svg").text_color(muted)),
    };
    let names =
      v_flex().flex_1().min_w_0().child(title).child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(track.artist.clone()));
    let position = self.position_ms();
    let percent = if track.duration_ms == 0 { 0. } else { position as f32 / track.duration_ms as f32 * 100. };
    // The card opens upward from here, and is the same one the rail's button shows.
    let (player, content) = (cx.entity(), cx.entity());
    let more = Popover::new("spotify-mini-popover")
      .anchor(Anchor::BottomLeft)
      .trigger(control("spotify-mini-more", "icons/ellipsis.svg", tr("commonMore")).xsmall())
      .on_open_change(move |open, window, cx| player.update(cx, |player, cx| player.set_open(*open, window, cx)))
      .content(move |_, _, _| content.clone());
    let buttons = h_flex()
      .justify_center()
      .items_center()
      .gap_2()
      .child(
        control("spotify-mini-previous", "icons/skip-back.svg", tr("spotifyPreviousTrack"))
          .xsmall()
          .on_click(cx.listener(|this, _, _, _| this.control("previous"))),
      )
      .child(play)
      .child(
        control("spotify-mini-next", "icons/skip-forward.svg", tr("spotifyNextTrack"))
          .xsmall()
          .on_click(cx.listener(|this, _, _, _| this.control("next"))),
      )
      .child(more);
    let heading = h_flex().gap_2().items_center().child(cover).child(names).child(fold);
    Some(frame.child(heading).child(Progress::new("spotify-mini-progress").value(percent).xsmall()).child(buttons).into_any_element())
  }

  /// The card of a signed-in account.
  fn player(&self, cx: &mut Context<Self>) -> Div {
    let track = self.track.as_ref().map(|(track, _)| track);
    let card = v_flex().gap_3().child(self.heading(track, cx));
    let card = match track {
      Some(track) => card.child(self.progress(track, cx)).child(self.controls(track, cx)),
      None if self.device.is_some() => card
        .child(Button::new("spotify-play-here").primary().small().label(tr("spotifyPlayHere")).on_click(cx.listener(|this, _, _, cx| {
          this.call(|api| api.play_here(), cx);
        })))
        .child(self.link_field(cx)),
      None if self.error.is_none() => card.child(h_flex().justify_center().child(Spinner::new())),
      None => card,
    };
    card.when(self.expanded, |card| card.child(self.more(track, cx)))
  }
}

impl Render for Spotify {
  /// The card for where the sign-in stands, with the last failure under it.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let body = match &self.account {
      Account::Unread | Account::Reading => h_flex().justify_center().child(Spinner::new()),
      Account::SignedOut => self.setup(cx),
      Account::SigningIn(_) => v_flex()
        .gap_2()
        .items_center()
        .child(Spinner::new())
        .child(Label::new(tr("spotifyWaiting")).text_size(FONT_SIZE_SM))
        .child(Button::new("spotify-cancel").small().label(tr("commonCancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_sign_in(cx)))),
      Account::SignedIn(_) => self.player(cx),
    };
    let danger = cx.theme().danger;
    v_flex()
      .id("spotify-card")
      .test_support()
      .w_80()
      .gap_2()
      .text_size(FONT_SIZE)
      .child(body)
      .when_some(self.error.clone(), |card, error| card.child(div().text_size(FONT_SIZE_SM).text_color(danger).child(error)))
  }
}
