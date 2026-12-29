//! The full page of the player: the library at the left, the home or one list at the right and the player under it.

use super::{
  view::{clock, control},
  Account, Spotify,
};
use crate::{
  components::{scrolling_row, search_row},
  strings::{tr, trf},
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState},
    progress::Progress,
    slider::{Slider, SliderEvent, SliderState},
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::{collections::HashMap, sync::Arc};
use ws_spotify_client::{lacks_permission, Api, Entry, Library};

/// How many tasks read pictures at once, so that the other background work is not held up.
const PICTURE_TASKS: usize = 4;

/// What the right side shows.
#[derive(Clone, PartialEq)]
enum Section {
  Home,
  Liked,
  Playlist(Entry),
}

/// What the library and the home are made of.
#[derive(Clone, Default)]
struct Lists {
  playlists: Vec<Entry>,
  recent: Vec<Entry>,
  artists: Vec<Entry>,
  tracks: Vec<Entry>,
}

/// Something read from Spotify.
enum Read<T> {
  Loading,
  Done(T),
  Failed(String),
}

/// The full page of one window's player.
pub(crate) struct SpotifyPage {
  player: Entity<Spotify>,
  section: Section,
  lists: Read<Lists>,
  /// The tracks of the chosen list.
  tracks: Read<Vec<Entry>>,
  /// The number of the sign-in the lists were read with.
  read_for: Option<u32>,
  /// Pictures by address; `None` while being read or when there is none.
  pictures: HashMap<String, Option<Arc<Image>>>,
  filter: Entity<InputState>,
  volume: Entity<SliderState>,
  library_scroll: ScrollHandle,
  content_scroll: ScrollHandle,
  lists_task: Task<()>,
  tracks_task: Task<()>,
  _subscriptions: Vec<Subscription>,
}

/// The bytes of a picture as an image of its own format.
fn image(bytes: Vec<u8>) -> Arc<Image> {
  let format = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { ImageFormat::Png } else { ImageFormat::Jpeg };
  Arc::new(Image::from_bytes(format, bytes))
}

impl SpotifyPage {
  /// A page that has read nothing yet.
  pub(crate) fn new(player: Entity<Spotify>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("spotifyFilter")));
    let start = f32::from(player.read(cx).volume);
    let volume = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(start));
    let subscriptions = vec![
      // The player reports what plays, and the sign-in the lists wait for.
      cx.observe_in(&player, window, |this, player, window, cx| {
        let now = f32::from(player.read(cx).volume);
        if this.volume.read(cx).value().end() != now {
          this.volume.update(cx, |slider, cx| slider.set_value(now, window, cx));
        }
        this.read_lists(false, cx);
        cx.notify();
      }),
      cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
          cx.notify();
        }
      }),
      cx.subscribe(&volume, |this, _, event: &SliderEvent, cx| {
        if let SliderEvent::Change(value) = event {
          let volume = value.end().round() as u8;
          this.player.update(cx, |player, cx| player.set_volume(volume, cx));
        }
      }),
    ];
    Self {
      player,
      section: Section::Home,
      lists: Read::Loading,
      tracks: Read::Loading,
      read_for: None,
      pictures: HashMap::new(),
      filter,
      volume,
      library_scroll: ScrollHandle::new(),
      content_scroll: ScrollHandle::new(),
      lists_task: Task::ready(()),
      tracks_task: Task::ready(()),
      _subscriptions: subscriptions,
    }
  }

  /// Called each time the page comes on screen: starts the player and reads the lists again when the last read failed.
  pub(crate) fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.player.update(cx, |player, cx| player.retry(window, cx));
    let failed = matches!(self.lists, Read::Failed(_));
    self.read_lists(failed, cx);
  }

  /// Reads the library and the home once for each sign-in, or again with `again`.
  fn read_lists(&mut self, again: bool, cx: &mut Context<Self>) {
    let Some((sign_in, session, keychain)) = self.player.read(cx).web_api() else {
      self.read_for = None;
      return;
    };
    if self.read_for == Some(sign_in) && !again {
      return;
    }
    self.read_for = Some(sign_in);
    self.lists = Read::Loading;
    self.section = Section::Home;
    let read = cx.background_spawn(async move {
      let library = Library::new(super::token(&session, &keychain)?);
      Ok::<_, String>(Lists {
        playlists: library.playlists()?,
        recent: library.recent()?,
        artists: library.top_artists()?,
        tracks: library.top_tracks()?,
      })
    });
    self.lists_task = cx.spawn(async move |this, cx| {
      let lists = read.await;
      let _ = this.update(cx, |this, cx| {
        this.lists = match lists {
          Ok(lists) => {
            let entries = lists.playlists.iter().chain(&lists.recent).chain(&lists.artists).chain(&lists.tracks);
            this.read_pictures(entries.map(|entry| entry.cover.clone()).collect(), cx);
            Read::Done(lists)
          }
          Err(error) => Read::Failed(error),
        };
        cx.notify();
      });
    });
    cx.notify();
  }

  /// Reads the pictures not asked for yet, a few at a time, off the interface thread.
  fn read_pictures(&mut self, addresses: Vec<String>, cx: &mut Context<Self>) {
    // Spotify's pictures come from its own servers over HTTPS; nothing else is fetched.
    let new: Vec<String> =
      addresses.into_iter().filter(|address| address.starts_with("https://") && self.pictures.insert(address.clone(), None).is_none()).collect();
    for part in new.chunks(new.len().div_ceil(PICTURE_TASKS).max(1)) {
      let part = part.to_vec();
      cx.spawn(async move |this, cx| {
        for address in part {
          let asked = address.clone();
          let bytes = cx.background_spawn(async move { ws_spotify_client::picture(&asked) }).await;
          let kept = this.update(cx, |this, cx| {
            this.pictures.insert(address, bytes.map(image));
            cx.notify();
          });
          if kept.is_err() {
            break;
          }
        }
      })
      .detach();
    }
  }

  /// Shows the home or one list, reading the list's tracks.
  fn show(&mut self, section: Section, cx: &mut Context<Self>) {
    self.section = section.clone();
    self.content_scroll.set_offset(Default::default());
    self.tracks = Read::Loading;
    // Replacing the task drops the read of the list shown before.
    self.tracks_task = Task::ready(());
    let Some((_, session, keychain)) = self.player.read(cx).web_api() else { return };
    if section != Section::Home {
      let read = cx.background_spawn(async move {
        let library = Library::new(super::token(&session, &keychain)?);
        match section {
          Section::Playlist(playlist) => library.playlist_tracks(&playlist.uri),
          _ => library.liked(),
        }
      });
      self.tracks_task = cx.spawn(async move |this, cx| {
        let tracks = read.await;
        let _ = this.update(cx, |this, cx| {
          this.tracks = match tracks {
            Ok(tracks) => Read::Done(tracks),
            Err(error) => Read::Failed(error),
          };
          cx.notify();
        });
      });
    }
    cx.notify();
  }

  /// Makes a Web API call for the player of this window.
  fn play(&mut self, call: impl FnOnce(&Api) -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
    self.player.update(cx, |player, cx| player.call(call, cx));
  }

  /// Plays a list of tracks from the one at `start`.
  fn play_tracks(&mut self, tracks: &[Entry], start: usize, cx: &mut Context<Self>) {
    let uris: Vec<String> = tracks.iter().map(|track| track.uri.clone()).collect();
    self.play(move |api| api.play_tracks(&uris, start), cx);
  }

  /// The picture of an entry, or a note where there is none.
  fn picture(&self, address: &str, cx: &App) -> Div {
    let frame = div().flex_none().overflow_hidden().rounded_md().bg(colors(cx).hover);
    match self.pictures.get(address).and_then(Option::as_ref) {
      Some(picture) => frame.child(img(picture.clone()).size_full()),
      None => frame.flex().items_center().justify_center().child(Icon::empty().path("icons/music.svg").text_color(colors(cx).text_secondary)),
    }
  }

  /// One line of the library.
  fn library_row(&self, id: SharedString, name: SharedString, icon: &'static str, section: Section, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    h_flex()
      .id(id)
      .px_2()
      .py_1()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(self.section == section, |row| row.bg(palette.explorer_selected))
      .hover(|row| row.bg(palette.hover))
      .child(Icon::empty().path(icon).size_4().flex_none().text_color(palette.text_secondary))
      .child(div().flex_1().min_w_0().truncate().child(name))
      .on_click(cx.listener(move |this, _, _, cx| this.show(section.clone(), cx)))
      .into_any_element()
  }

  /// The column of the library: the liked songs, then the playlists that match the field.
  fn library(&self, lists: &Lists, cx: &mut Context<Self>) -> Div {
    let query = self.filter.read(cx).value().trim().to_lowercase();
    let liked = self.library_row("spotify-liked".into(), tr("spotifyLiked").into(), "icons/heart.svg", Section::Liked, cx);
    let rows: Vec<AnyElement> = lists
      .playlists
      .iter()
      .filter(|playlist| playlist.name.to_lowercase().contains(&query))
      .map(|playlist| {
        let id = SharedString::from(format!("spotify-library-{}", playlist.uri));
        self.library_row(id, playlist.name.clone().into(), "icons/list-music.svg", Section::Playlist(playlist.clone()), cx)
      })
      .collect();
    let list =
      div().id("spotify-library-list").size_full().overflow_y_scroll().track_scroll(&self.library_scroll).px_2().py_1().child(liked).children(rows);
    v_flex()
      .flex_none()
      .w_64()
      .h_full()
      .bg(crate::theme::surface(colors(cx).rail, cx))
      .border_r_1()
      .border_color(colors(cx).border)
      .child(div().px_4().py_2().font_weight(FontWeight::SEMIBOLD).child(tr("spotifyLibrary")))
      .child(search_row(&self.filter, cx))
      .child(scrolling_row(list, &self.library_scroll, "spotify-library-scrollbar", cx))
  }

  /// A row of the home: a title over cards that wrap, each playing what it shows.
  fn shelf(&self, id: &str, title: &'static str, entries: &[Entry], tracks: bool, cx: &mut Context<Self>) -> Option<Div> {
    if entries.is_empty() {
      return None;
    }
    let palette = colors(cx);
    let all: Arc<[Entry]> = entries.into();
    let cards = entries.iter().enumerate().map(|(index, entry)| {
      let (all, uri) = (all.clone(), entry.uri.clone());
      v_flex()
        .id(SharedString::from(format!("spotify-{id}-{}", entry.uri)))
        .w_32()
        .p_2()
        .gap_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|card| card.bg(palette.hover))
        .child(self.picture(&entry.cover, cx).size_24())
        .child(div().truncate().child(entry.name.clone()))
        .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(entry.detail.clone()))
        .on_click(cx.listener(move |this, _, _, cx| {
          if tracks {
            this.play_tracks(&all, index, cx);
          } else {
            let uri = uri.clone();
            this.play(move |api| api.play(&uri), cx);
          }
        }))
    });
    Some(
      v_flex().gap_2().child(div().px_2().font_weight(FontWeight::SEMIBOLD).child(title)).child(h_flex().flex_wrap().items_start().children(cards)),
    )
  }

  /// The home: shortcuts to the lists, then what was played and listened to most.
  fn home(&self, lists: &Lists, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let tile = |id: SharedString, cover: Div, name: SharedString, section: Section, cx: &mut Context<Self>| {
      h_flex()
        .id(id)
        .w_64()
        .gap_2()
        .items_center()
        .rounded_md()
        .overflow_hidden()
        .cursor_pointer()
        .bg(palette.surface_alt)
        .hover(|tile| tile.bg(palette.hover))
        .child(cover.size_12())
        .child(div().flex_1().min_w_0().truncate().pr_2().font_weight(FontWeight::SEMIBOLD).child(name))
        .on_click(cx.listener(move |this, _, _, cx| this.show(section.clone(), cx)))
        .into_any_element()
    };
    let heart = div()
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .bg(cx.theme().primary)
      .child(Icon::empty().path("icons/heart.svg").text_color(cx.theme().primary_foreground));
    let mut tiles = vec![tile("spotify-tile-liked".into(), heart, tr("spotifyLiked").into(), Section::Liked, cx)];
    // Seven playlists beside the liked songs make two even columns.
    for playlist in lists.playlists.iter().take(7) {
      let id = SharedString::from(format!("spotify-tile-{}", playlist.uri));
      let cover = self.picture(&playlist.cover, cx);
      tiles.push(tile(id, cover, playlist.name.clone().into(), Section::Playlist(playlist.clone()), cx));
    }
    v_flex()
      .p_4()
      .gap_4()
      .child(h_flex().px_2().flex_wrap().gap_2().children(tiles))
      .children(self.shelf("recent", tr("spotifyRecent"), &lists.recent, true, cx))
      .children(self.shelf("artists", tr("spotifyTopArtists"), &lists.artists, false, cx))
      .children(self.shelf("top", tr("spotifyTopTracks"), &lists.tracks, true, cx))
  }

  /// One list: its name, the button that plays it and its tracks.
  fn list(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let playlist = match &self.section {
      Section::Playlist(playlist) => Some(playlist.clone()),
      _ => None,
    };
    let name: SharedString = playlist.as_ref().map_or_else(|| tr("spotifyLiked").into(), |playlist| playlist.name.clone().into());
    let tracks: Arc<[Entry]> = match &self.tracks {
      Read::Done(tracks) => tracks.as_slice().into(),
      _ => Arc::from([]),
    };
    let play = {
      let (playlist, tracks) = (playlist.clone(), tracks.clone());
      control("spotify-play-list", "icons/play.svg", tr("projectActionFormPlay")).primary().on_click(cx.listener(move |this, _, _, cx| {
        match &playlist {
          // A playlist plays as itself, also when Spotify does not tell its tracks.
          Some(playlist) => {
            let uri = playlist.uri.clone();
            this.play(move |api| api.play(&uri), cx);
          }
          None => this.play_tracks(&tracks, 0, cx),
        }
      }))
    };
    let heading = h_flex()
      .px_2()
      .gap_3()
      .items_center()
      .child(control("spotify-home", "icons/house.svg", tr("deviceScreenHome")).on_click(cx.listener(|this, _, _, cx| this.show(Section::Home, cx))))
      .child(div().flex_1().min_w_0().truncate().text_xl().font_weight(FontWeight::BOLD).child(name))
      .child(play);
    let note = |text: String| div().px_2().text_color(palette.text_secondary).child(text).into_any_element();
    let body = match &self.tracks {
      Read::Loading => h_flex().justify_center().child(Spinner::new()).into_any_element(),
      Read::Failed(error) => note(trf("spotifyLoadFailed", &[error])),
      Read::Done(list) if list.is_empty() => note(tr("spotifyEmptyList").to_string()),
      Read::Done(list) => v_flex()
        .children(list.iter().enumerate().map(|(index, track)| {
          let (tracks, playlist, uri) = (tracks.clone(), playlist.clone(), track.uri.clone());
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
            .on_click(cx.listener(move |this, _, _, cx| match &playlist {
              Some(playlist) => {
                let (context, uri) = (playlist.uri.clone(), uri.clone());
                this.play(move |api| api.play_from(&context, &uri), cx);
              }
              None => this.play_tracks(&tracks, index, cx),
            }))
        }))
        .into_any_element(),
    };
    v_flex().p_4().gap_3().child(heading).child(body)
  }

  /// The bar under the content: the track at the left, its buttons and progress in the middle and the volume at the right.
  fn player_bar(&self, cx: &mut Context<Self>) -> Div {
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
      None => h_flex().justify_center().map(|row| match ready {
        true => row.child(
          Button::new("spotify-page-play-here")
            .primary()
            .small()
            .label(tr("spotifyPlayHere"))
            .on_click(cx.listener(|this, _, _, cx| this.play(|api| api.play_here(), cx))),
        ),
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
      .border_t_1()
      .border_color(palette.border)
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

  /// What fills the page before the lists can be shown: signing in, waiting, or asking to sign in again.
  fn gate(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let centered = |child: AnyElement| v_flex().flex_1().items_center().justify_center().child(child).into_any_element();
    let spinner = || centered(Spinner::new().into_any_element());
    let form = |setup: Div, error: Option<SharedString>, cx: &App| {
      centered(setup.w_80().gap_2().children(error.map(|error| div().text_color(cx.theme().danger).child(error))).into_any_element())
    };
    let error = self.player.read(cx).error.clone();
    match self.player.read(cx).account {
      Account::Unread | Account::Reading => return Some(spinner()),
      Account::SignedOut => {
        let setup = self.player.update(cx, |player, cx| player.setup(cx));
        return Some(form(setup, error, cx));
      }
      Account::SigningIn(_) => {
        let waiting = self.player.update(cx, |player, cx| player.waiting(cx));
        return Some(form(waiting, error, cx));
      }
      Account::SignedIn(_) => {}
    }
    match &self.lists {
      Read::Loading => Some(spinner()),
      Read::Done(_) => None,
      Read::Failed(error) => {
        let (title, description, label, reconnect) = if lacks_permission(error) {
          (tr("spotifyReconnectTitle"), tr("spotifyReconnectHint").to_string(), tr("commonReconnect"), true)
        } else {
          (tr("spotifyOffline"), trf("spotifyLoadFailed", &[error]), tr("commonRefresh"), false)
        };
        let button = Button::new("spotify-retry").primary().small().label(label).on_click(cx.listener(move |this, _, window, cx| {
          if reconnect {
            this.player.update(cx, |player, cx| player.reconnect(window, cx));
          } else {
            this.read_lists(true, cx);
          }
        }));
        let empty = Empty::new()
          .header(EmptyHeader::new().title(EmptyTitle::new().child(title)).description(EmptyDescription::new().child(description)))
          .child(button);
        Some(centered(empty.into_any_element()))
      }
    }
  }
}

impl Render for SpotifyPage {
  /// The library, the content and the player, or what has to happen first; the restore button stays in its corner throughout.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let restore = control("spotify-restore", "icons/minimize-2.svg", tr("spotifyRestore"))
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ToggleSpotifyPage), cx));
    let top = h_flex().flex_none().justify_end().p_1().child(restore);
    // The lists are cloned out so that building the page can borrow the context; without them the gate stands in.
    let lists = match &self.lists {
      Read::Done(lists) => lists.clone(),
      _ => Lists::default(),
    };
    let body = match self.gate(cx) {
      Some(gate) => v_flex().size_full().child(top).child(gate),
      None => {
        let content = match self.section {
          Section::Home => self.home(&lists, cx),
          _ => self.list(cx),
        };
        let content = div().id("spotify-content").size_full().overflow_y_scroll().track_scroll(&self.content_scroll).child(content);
        h_flex().size_full().items_start().child(self.library(&lists, cx)).child(
          v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(top)
            .child(scrolling_row(content, &self.content_scroll, "spotify-content-scrollbar", cx))
            .child(self.player_bar(cx)),
        )
      }
    };
    v_flex().id("spotify-page").test_support().size_full().bg(cx.theme().background).text_size(FONT_SIZE).child(body)
  }
}
