//! The home: shortcuts to the lists, then rows of covers made from what the account played, saved and follows.

use super::{library::by_recency, Kind, Lists, Section, SpotifyPage};
use crate::{
  spotify::view::control,
  strings::tr,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::sync::Arc;
use ws_spotify_client::Entry;

/// How many shortcuts stand at the top, the liked songs included.
const SHORTCUTS: usize = 8;

/// A row with more cards than this offers to show all of them.
const ONE_LINE: usize = 5;

/// Which part of the home is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HomeFilter {
  All,
  Music,
  Podcasts,
}

impl SpotifyPage {
  /// The chips over the home.
  pub(super) fn home_chips(&self, cx: &mut Context<Self>) -> Div {
    let choices = [
      ("spotify-home-all", tr("commonAll"), HomeFilter::All),
      ("spotify-home-music", tr("spotifyMusic"), HomeFilter::Music),
      ("spotify-home-podcasts", tr("spotifyPodcasts"), HomeFilter::Podcasts),
    ];
    h_flex().gap_2().children(choices.into_iter().map(|(id, label, filter)| {
      Self::chip(id, label, self.home_filter == filter).on_click(cx.listener(move |this, _, _, cx| {
        this.home_filter = filter;
        this.content_scroll.set_offset(Default::default());
        cx.notify();
      }))
    }))
  }

  /// The round play button that appears over whatever belongs to `group` while the pointer is on it.
  fn hover_play(&self, group: &SharedString, uri: String, cx: &mut Context<Self>) -> Div {
    let button = Button::new(SharedString::from(format!("{group}-play")))
      .primary()
      .icon(Icon::empty().path("icons/play.svg"))
      .tooltip(tr("projectActionFormPlay").to_string())
      .on_click(cx.listener(move |this, _, _, cx| {
        // The card under the button would open what the button plays.
        cx.stop_propagation();
        this.play_uri(uri.clone(), cx);
      }));
    div().invisible().group_hover(group.clone(), |play| play.visible()).child(button)
  }

  /// A shortcut: a small cover beside a name.
  fn shortcut(&self, entry: &Entry, cover: Div, section: Section, play: Option<String>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let group = SharedString::from(format!("spotify-tile-{}", entry.uri));
    h_flex()
      .id(group.clone())
      .group(group.clone())
      .min_w_0()
      .gap_2()
      .items_center()
      .rounded_md()
      .overflow_hidden()
      .cursor_pointer()
      .bg(palette.surface_alt)
      .hover(|tile| tile.bg(palette.hover))
      .child(cover.size_12())
      .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(entry.name.clone()))
      .children(play.map(|uri| div().flex_none().pr_1().child(self.hover_play(&group, uri, cx))))
      .on_click(cx.listener(move |this, _, _, cx| this.show(section.clone(), cx)))
      .into_any_element()
  }

  /// The grid at the top: the liked songs and the playlists played last.
  fn shortcuts(&self, lists: &Lists, cx: &mut Context<Self>) -> Div {
    let heart = div()
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .bg(cx.theme().primary)
      .child(Icon::empty().path("icons/heart.svg").text_color(cx.theme().primary_foreground));
    let liked = Entry { uri: "liked".into(), name: tr("spotifyLiked").into(), ..Default::default() };
    let mut tiles = vec![self.shortcut(&liked, heart, Section::Liked, None, cx)];
    for playlist in by_recency(&lists.playlists, &lists.history.contexts).into_iter().take(SHORTCUTS - 1) {
      let cover = self.picture(&playlist.cover, false, cx);
      tiles.push(self.shortcut(playlist, cover, Section::Open(playlist.clone()), Some(playlist.uri.clone()), cx));
    }
    div().grid().grid_cols(4).gap_2().px_2().children(tiles)
  }

  /// One cover with its name and detail. A track plays its row from itself, an artist plays, and the rest open.
  fn card(&self, row: &str, all: &Arc<[Entry]>, index: usize, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let entry = &all[index];
    let kind = Kind::of(&entry.uri);
    let group = SharedString::from(format!("spotify-{row}-{}", entry.uri));
    // A show has no list the player can walk through, so it only opens.
    let play = (kind != Kind::Show).then(|| div().absolute().right_2().bottom_2().child(self.hover_play(&group, entry.uri.clone(), cx)));
    let cover = div().relative().flex_none().child(self.picture(&entry.cover, kind == Kind::Artist, cx).size_40()).children(play);
    let all = all.clone();
    v_flex()
      .id(group.clone())
      .group(group)
      .flex_none()
      // The cover and the padding on both sides of it.
      .w(rems(11.))
      .p_2()
      .gap_1()
      .rounded_md()
      .cursor_pointer()
      .hover(|card| card.bg(palette.hover))
      .child(cover)
      .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(entry.name.clone()))
      .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(entry.detail.clone()))
      .on_click(cx.listener(move |this, _, _, cx| match kind {
        Kind::Track => this.play_tracks(&all, index, cx),
        Kind::Artist => this.play_uri(all[index].uri.clone(), cx),
        Kind::Playlist | Kind::Album | Kind::Show => this.show(Section::Open(all[index].clone()), cx),
      }))
      .into_any_element()
  }

  /// A row of the home: a title, with a smaller line over it when there is one, and one line of cards until all are asked for.
  fn shelf(&self, id: impl Into<SharedString>, caption: Option<&str>, title: &str, entries: &[Entry], cx: &mut Context<Self>) -> Option<Div> {
    if entries.is_empty() {
      return None;
    }
    let id: SharedString = id.into();
    let muted = colors(cx).text_secondary;
    let expanded = self.expanded.contains(&id);
    let all: Arc<[Entry]> = entries.into();
    let cards: Vec<AnyElement> = (0..all.len()).map(|index| self.card(&id, &all, index, cx)).collect();
    let heading = v_flex()
      .flex_1()
      .min_w_0()
      .children(caption.map(|caption| div().text_size(FONT_SIZE_SM).text_color(muted).child(caption.to_string())))
      .child(div().truncate().text_xl().font_weight(FontWeight::BOLD).child(title.to_string()));
    let toggle = (entries.len() > ONE_LINE).then(|| {
      let label = if expanded { tr("turnsShowFewerSteps") } else { tr("spotifyShowAll") };
      let id = id.clone();
      Button::new(SharedString::from(format!("spotify-all-{id}"))).ghost().small().label(label.to_string()).on_click(cx.listener(
        move |this, _, _, cx| {
          if !this.expanded.remove(&id) {
            this.expanded.insert(id.clone());
          }
          cx.notify();
        },
      ))
    });
    Some(
      v_flex()
        .gap_1()
        .child(h_flex().px_2().gap_2().items_end().child(heading).children(toggle))
        .child(h_flex().min_w_0().items_start().overflow_hidden().when(expanded, |cards| cards.flex_wrap()).children(cards)),
    )
  }

  /// The home, with the rows the chosen chip asks for.
  pub(super) fn home(&self, lists: &Lists, cx: &mut Context<Self>) -> Div {
    let page = v_flex().p_4().gap_6();
    let music = self.home_filter != HomeFilter::Podcasts;
    let podcasts = self.home_filter != HomeFilter::Music;
    let mut rows: Vec<Div> = Vec::new();
    if music {
      rows.push(self.shortcuts(lists, cx));
      rows.extend(self.shelf("recent", None, tr("spotifyRecent"), &lists.history.tracks, cx));
      rows.extend(self.shelf("jump", None, tr("spotifyJumpBackIn"), &lists.history.albums, cx));
      rows.extend(self.shelf("playlists", None, tr("spotifyYourPlaylists"), &lists.playlists, cx));
      rows.extend(self.shelf("artists", None, tr("spotifyTopArtists"), &lists.artists, cx));
      rows.extend(self.shelf("month", None, tr("spotifyOnRepeat"), &lists.month, cx));
      for (artist, albums) in &lists.more {
        let id = format!("more-{}", artist.uri);
        rows.extend(self.shelf(id, Some(tr("spotifyMoreFrom")), &artist.name, albums, cx));
      }
      rows.extend(self.shelf("albums", None, tr("spotifySavedAlbums"), &lists.albums, cx));
      rows.extend(self.shelf("year", None, tr("spotifyAllTime"), &lists.year, cx));
    }
    if podcasts {
      let shows = self.shelf("shows", None, tr("spotifyShows"), &lists.shows, cx);
      // Asked for alone, an empty row says so instead of leaving the page blank.
      if shows.is_none() && !music {
        rows.push(div().px_2().text_color(colors(cx).text_secondary).child(tr("spotifyEmptyList").to_string()));
      }
      rows.extend(shows);
    }
    page.children(rows)
  }

  /// The right side: what stays over the content, then the content that scrolls.
  pub(super) fn content_panel(&self, content: Div, cx: &mut Context<Self>) -> Div {
    let header = h_flex().flex_none().gap_2().px_4().py_2().items_center().rounded_t_lg().bg(crate::theme::surface(colors(cx).rail, cx));
    let header = match self.section {
      Section::Home => header.child(self.home_chips(cx)),
      _ => header.child(
        control("spotify-home", "icons/house.svg", tr("deviceScreenHome")).on_click(cx.listener(|this, _, _, cx| this.show(Section::Home, cx))),
      ),
    };
    let header = header.child(div().flex_1()).child(Self::restore());
    let content = div().id("spotify-content").size_full().overflow_y_scroll().track_scroll(&self.content_scroll).child(content);
    v_flex()
      .flex_1()
      .min_w_0()
      .h_full()
      .child(header)
      .child(crate::components::scrolling_row(content, &self.content_scroll, "spotify-content-scrollbar", cx).rounded_b_lg())
  }
}
