//! The full page of the player: the library at the left, the home or one list at the right and the player across the bottom.

mod bar;
mod home;
mod library;
mod list;

use self::library::{LibraryFilter, Order};
use super::{view::control, Account, Spotify};
use crate::{
  strings::{tr, trf},
  theme::{colors, FONT_SIZE},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
    input::{InputEvent, InputState},
    slider::{SliderEvent, SliderState},
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::{
  collections::{HashMap, HashSet},
  sync::Arc,
};
use ws_spotify_client::{lacks_permission, Api, Entry, History, Library, Profile, Span};

/// How many tasks read pictures at once, so that the other background work is not held up.
const PICTURE_TASKS: usize = 4;

/// How many of the most played artists get a row of their albums. Each row is one more request.
const ARTIST_ROWS: usize = 3;

/// What the right side shows.
#[derive(Clone, PartialEq)]
enum Section {
  Home,
  Liked,
  /// A playlist, an album or a show.
  Open(Entry),
}

/// What an entry is, read from its address.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
  Track,
  Playlist,
  Album,
  Artist,
  Show,
}

impl Kind {
  /// The second part of a `spotify:` address names the kind; anything unknown, episodes included, plays like a track.
  fn of(uri: &str) -> Self {
    match uri.split(':').nth(1) {
      Some("playlist" | "user") => Self::Playlist,
      Some("album") => Self::Album,
      Some("artist") => Self::Artist,
      Some("show") => Self::Show,
      _ => Self::Track,
    }
  }
}

/// What the library and the home are made of.
#[derive(Clone, Default)]
struct Lists {
  profile: Profile,
  playlists: Vec<Entry>,
  history: History,
  artists: Vec<Entry>,
  /// The most played tracks of the last weeks, and of the last year.
  month: Vec<Entry>,
  year: Vec<Entry>,
  albums: Vec<Entry>,
  shows: Vec<Entry>,
  /// Some of the most played artists, each with their albums.
  more: Vec<(Entry, Vec<Entry>)>,
}

impl Lists {
  /// Every picture the lists show.
  fn pictures(&self) -> Vec<String> {
    let lists = [&self.playlists, &self.history.tracks, &self.history.albums, &self.artists, &self.month, &self.year, &self.albums, &self.shows];
    let more = self.more.iter().flat_map(|(_, albums)| albums);
    lists.into_iter().flatten().chain(more).map(|entry| entry.cover.clone()).collect()
  }
}

/// Something read from Spotify.
enum Read<T> {
  Loading,
  Done(T),
  Failed(String),
}

/// The value of a read the page can do without: a failure leaves it empty and is only logged.
fn optional<T: Default>(read: Result<T, String>) -> T {
  read.unwrap_or_else(|error| {
    ws_activity::error("spotify", || format!("could not read a row of the home: {error}"));
    T::default()
  })
}

/// The full page of one window's player.
pub(crate) struct SpotifyPage {
  player: Entity<Spotify>,
  section: Section,
  lists: Read<Arc<Lists>>,
  /// The tracks of the chosen list.
  tracks: Read<Vec<Entry>>,
  /// The number of the sign-in the lists were read with.
  read_for: Option<u32>,
  /// Pictures by address; `None` while being read or when there is none.
  pictures: HashMap<String, Option<Arc<Image>>>,
  /// Which part of the library is listed, and in what order.
  library_filter: LibraryFilter,
  order: Order,
  /// Whether the library's search field is open.
  searching: bool,
  search: Entity<InputState>,
  /// Which part of the home is shown.
  home_filter: home::HomeFilter,
  /// The rows of the home that show everything they have.
  expanded: HashSet<SharedString>,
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
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("spotifyFilter")));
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
      cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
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
      library_filter: LibraryFilter::Playlists,
      order: Order::Recents,
      searching: false,
      search,
      home_filter: home::HomeFilter::All,
      expanded: HashSet::new(),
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
    // What the page cannot do without comes first, so that it is shown while the other rows are still being read.
    let first = cx.background_spawn(async move {
      let library = Library::new(super::token(&session, &keychain)?);
      let lists = Lists {
        profile: optional(library.profile()),
        playlists: library.playlists()?,
        history: library.history()?,
        artists: library.top_artists()?,
        month: library.top_tracks(Span::Month)?,
        ..Default::default()
      };
      Ok::<_, String>((library, lists))
    });
    self.lists_task = cx.spawn(async move |this, cx| {
      let (library, mut lists) = match first.await {
        Ok(read) => read,
        Err(error) => {
          let _ = this.update(cx, |this, cx| {
            this.lists = Read::Failed(error);
            cx.notify();
          });
          return;
        }
      };
      if this.update(cx, |this, cx| this.keep_lists(lists.clone(), cx)).is_err() {
        return;
      }
      let rest = cx.background_spawn(async move {
        lists.year = optional(library.top_tracks(Span::Year));
        lists.albums = optional(library.saved_albums());
        lists.shows = optional(library.shows());
        lists.more = lists.artists.iter().take(ARTIST_ROWS).map(|artist| (artist.clone(), optional(library.artist_albums(&artist.uri)))).collect();
        lists
      });
      let lists = rest.await;
      let _ = this.update(cx, |this, cx| this.keep_lists(lists, cx));
    });
    cx.notify();
  }

  /// Shows what was read and asks for its pictures.
  fn keep_lists(&mut self, lists: Lists, cx: &mut Context<Self>) {
    self.read_pictures(lists.pictures(), cx);
    self.lists = Read::Done(Arc::new(lists));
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
          Section::Open(entry) => match Kind::of(&entry.uri) {
            Kind::Album => library.album_tracks(&entry.uri),
            Kind::Show => library.episodes(&entry.uri),
            _ => library.playlist_tracks(&entry.uri),
          },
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

  /// Plays one address: a track alone, anything else as the list it is.
  fn play_uri(&mut self, uri: String, cx: &mut Context<Self>) {
    self.play(move |api| api.play(&uri), cx);
  }

  /// Plays a list of tracks from the one at `start`.
  fn play_tracks(&mut self, tracks: &[Entry], start: usize, cx: &mut Context<Self>) {
    let uris: Vec<String> = tracks.iter().map(|track| track.uri.clone()).collect();
    self.play(move |api| api.play_tracks(&uris, start), cx);
  }

  /// The picture of an entry, or a note where there is none. Artists are `round`.
  fn picture(&self, address: &str, round: bool, cx: &App) -> Div {
    // The picture takes the corners itself: hiding the overflow of the frame only cuts along straight edges.
    let frame = div().flex_none().overflow_hidden().bg(colors(cx).hover).map(|frame| match round {
      true => frame.rounded_full(),
      false => frame.rounded_md(),
    });
    match self.pictures.get(address).and_then(Option::as_ref) {
      Some(picture) => frame.child(img(picture.clone()).size_full().map(|picture| match round {
        true => picture.rounded_full(),
        false => picture.rounded_md(),
      })),
      None => frame.flex().items_center().justify_center().child(Icon::empty().path("icons/music.svg").text_color(colors(cx).text_secondary)),
    }
  }

  /// The button that leaves the full page.
  fn restore() -> Button {
    control("spotify-restore", "icons/minimize-2.svg", tr("spotifyRestore"))
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ToggleSpotifyPage), cx))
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
  /// The library and the content over the player, or what has to happen first; the restore button stays in reach throughout.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let lists = match &self.lists {
      Read::Done(lists) => lists.clone(),
      _ => Arc::default(),
    };
    let body = match self.gate(cx) {
      Some(gate) => v_flex().size_full().child(div().flex().flex_none().justify_end().p_1().child(Self::restore())).child(gate),
      None => {
        let content = match self.section {
          Section::Home => self.home(&lists, cx),
          _ => self.list(cx),
        };
        v_flex()
          .size_full()
          .child(div().flex().flex_1().min_h_0().gap_2().px_2().pt_2().child(self.library(&lists, cx)).child(self.content_panel(content, cx)))
          .child(self.player_bar(cx))
      }
    };
    v_flex().id("spotify-page").test_support().size_full().bg(cx.theme().background).text_size(FONT_SIZE).child(body)
  }
}
