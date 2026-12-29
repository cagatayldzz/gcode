//! The column of the library: what kind to list, the search field, the order and the lines themselves.

use super::{Kind, Lists, Section, SpotifyPage};
use crate::{
  components::{scrolling_row, soft_input},
  spotify::view::control,
  strings::tr,
  theme::colors,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use ws_spotify_client::Entry;

/// Which part of the library is listed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LibraryFilter {
  Everything,
  Playlists,
  /// The playlists the account made itself.
  ByYou,
  Albums,
  Podcasts,
}

/// The order of the lines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
  /// What was played last comes first, then Spotify's own order.
  Recents,
  Alphabetical,
}

/// The entries with the ones played lately first. The sort is stable, so the rest keep Spotify's order.
pub(super) fn by_recency<'a>(entries: impl IntoIterator<Item = &'a Entry>, contexts: &[String]) -> Vec<&'a Entry> {
  let mut entries: Vec<&Entry> = entries.into_iter().collect();
  entries.sort_by_key(|entry| contexts.iter().position(|uri| *uri == entry.uri).unwrap_or(usize::MAX));
  entries
}

impl SpotifyPage {
  /// One of the small round choices over a list; the chosen one stands out.
  pub(super) fn chip(id: &'static str, label: &str, chosen: bool) -> Button {
    Button::new(id).small().label(label.to_string()).map(|chip| match chosen {
      true => chip.primary(),
      false => chip.secondary(),
    })
  }

  /// A chip that lists one part of the library.
  fn library_chip(&self, id: &'static str, label: &str, filter: LibraryFilter, cx: &mut Context<Self>) -> Button {
    let chosen = self.library_filter == filter;
    Self::chip(id, label, chosen).on_click(cx.listener(move |this, _, _, cx| {
      this.library_filter = filter;
      this.library_scroll.set_offset(Default::default());
      cx.notify();
    }))
  }

  /// The chips: every kind while none is chosen, and otherwise the chosen one with the way back.
  fn library_chips(&self, cx: &mut Context<Self>) -> Div {
    use LibraryFilter::{Albums, ByYou, Everything, Playlists, Podcasts};
    let row = h_flex().flex_wrap().gap_2().px_3().pb_2();
    let clear = |cx: &mut Context<Self>| {
      control("spotify-chip-clear", "icons/x.svg", tr("commonClear")).on_click(cx.listener(|this, _, _, cx| {
        this.library_filter = Everything;
        this.library_scroll.set_offset(Default::default());
        cx.notify();
      }))
    };
    match self.library_filter {
      Everything => row
        .child(self.library_chip("spotify-chip-playlists", tr("spotifyPlaylists"), Playlists, cx))
        .child(self.library_chip("spotify-chip-albums", tr("spotifyAlbums"), Albums, cx))
        .child(self.library_chip("spotify-chip-podcasts", tr("spotifyPodcasts"), Podcasts, cx)),
      Playlists | ByYou => row
        .child(clear(cx))
        .child(self.library_chip("spotify-chip-playlists", tr("spotifyPlaylists"), Playlists, cx))
        .child(self.library_chip("spotify-chip-by-you", tr("spotifyByYou"), ByYou, cx)),
      Albums => row.child(clear(cx)).child(self.library_chip("spotify-chip-albums", tr("spotifyAlbums"), Albums, cx)),
      Podcasts => row.child(clear(cx)).child(self.library_chip("spotify-chip-podcasts", tr("spotifyPodcasts"), Podcasts, cx)),
    }
  }

  /// The search button or its field at the left, and the order at the right.
  fn library_tools(&self, cx: &mut Context<Self>) -> Div {
    let search = control("spotify-search", "icons/search.svg", tr("commonSearch")).on_click(cx.listener(|this, _, window, cx| {
      this.searching = !this.searching;
      let searching = this.searching;
      // A closed field must not keep hiding lines.
      this.search.update(cx, |input, cx| match searching {
        true => input.focus(window, cx),
        false => input.set_value("", window, cx),
      });
      cx.notify();
    }));
    let order = match self.order {
      Order::Recents => tr("spotifyRecents"),
      Order::Alphabetical => tr("spotifyAlphabetical"),
    };
    let order = Button::new("spotify-order").ghost().small().label(order.to_string()).icon(Icon::empty().path("icons/list.svg")).on_click(
      cx.listener(|this, _, _, cx| {
        this.order = match this.order {
          Order::Recents => Order::Alphabetical,
          Order::Alphabetical => Order::Recents,
        };
        cx.notify();
      }),
    );
    let middle = div().flex_1().min_w_0().when(self.searching, |middle| middle.child(soft_input(&self.search, cx)));
    h_flex().gap_1().px_2().pb_1().items_center().child(search).child(middle).child(order)
  }

  /// One line of the library. A line without a `section` plays at once.
  fn library_row(&self, entry: &Entry, section: Option<Section>, pinned: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let uri = entry.uri.clone();
    h_flex()
      .id(SharedString::from(format!("spotify-library-{uri}")))
      .px_2()
      .py_1()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(section.as_ref() == Some(&self.section), |row| row.bg(palette.explorer_selected))
      .hover(|row| row.bg(palette.hover))
      .when(pinned, |row| row.child(Icon::empty().path("icons/pin.svg").size_3p5().flex_none().text_color(cx.theme().primary)))
      .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()))
      .on_click(cx.listener(move |this, _, _, cx| match &section {
        Some(section) => this.show(section.clone(), cx),
        None => this.play_uri(uri.clone(), cx),
      }))
      .into_any_element()
  }

  /// The lines the filter, the search and the order leave.
  fn library_rows(&self, lists: &Lists, cx: &mut Context<Self>) -> Vec<AnyElement> {
    use LibraryFilter::{Albums, ByYou, Everything, Playlists, Podcasts};
    let query = self.search.read(cx).value().trim().to_lowercase();
    let matches = |name: &str| name.to_lowercase().contains(&query);
    let kept: Vec<&Entry> = match self.library_filter {
      Everything => lists.playlists.iter().chain(&lists.albums).chain(&lists.shows).collect(),
      Playlists => lists.playlists.iter().collect(),
      ByYou => lists.playlists.iter().filter(|playlist| playlist.detail == lists.profile.name).collect(),
      Albums => lists.albums.iter().collect(),
      Podcasts => lists.shows.iter().collect(),
    };
    let mut kept = match self.order {
      Order::Recents => by_recency(kept, &lists.history.contexts),
      Order::Alphabetical => {
        let mut kept = kept;
        kept.sort_by_cached_key(|entry| entry.name.to_lowercase());
        kept
      }
    };
    kept.retain(|entry| matches(&entry.name));
    let mut rows = Vec::new();
    // The liked songs are a playlist of the account that stays at the top.
    if matches!(self.library_filter, Everything | Playlists | ByYou) && matches(tr("spotifyLiked")) {
      let liked = Entry { uri: "liked".into(), name: tr("spotifyLiked").into(), ..Default::default() };
      rows.push(self.library_row(&liked, Some(Section::Liked), true, cx));
    }
    for entry in kept {
      let section = (Kind::of(&entry.uri) != Kind::Artist).then(|| Section::Open(entry.clone()));
      rows.push(self.library_row(entry, section, false, cx));
    }
    rows
  }

  /// The column itself.
  pub(super) fn library(&self, lists: &Lists, cx: &mut Context<Self>) -> Div {
    let rows = self.library_rows(lists, cx);
    let list = div().id("spotify-library-list").size_full().overflow_y_scroll().track_scroll(&self.library_scroll).px_2().py_1().children(rows);
    let head = v_flex()
      .flex_none()
      .rounded_t_lg()
      .bg(crate::theme::surface(colors(cx).rail, cx))
      .child(div().px_4().py_2().font_weight(FontWeight::BOLD).child(tr("spotifyLibrary")))
      .child(self.library_chips(cx))
      .child(self.library_tools(cx));
    v_flex().flex_none().w_64().h_full().child(head).child(scrolling_row(list, &self.library_scroll, "spotify-library-scrollbar", cx).rounded_b_lg())
  }
}
