//! The marks of Settings, in the colors of the chosen theme: the square that holds a row's icon, the small badge of a state and the
//! place a list says it is empty.

use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    empty::{Empty, EmptyHeader, EmptyMedia, EmptyTitle},
    Icon,
  },
  *,
};

/// The mark at the start of a row: the path of its icon. Its colors come from the theme.
pub(crate) type Mark = &'static str;

/// The square behind a mark, a little raised from the card it stands on.
fn square(cx: &App) -> Div {
  let palette = colors(cx);
  div().flex_none().size_8().rounded_lg().bg(palette.surface_alt).text_color(palette.text).flex().items_center().justify_center()
}

/// The square that holds an icon.
pub(crate) fn tile(icon: impl Into<SharedString>, cx: &App) -> Div {
  square(cx).child(Icon::empty().path(icon.into()).size_4().text_color(colors(cx).text))
}

/// The square that holds the first letter of a name, for things that have no icon of their own.
pub(crate) fn letter_tile(name: &str, cx: &App) -> Div {
  let letter: String = name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
  square(cx).font_weight(FontWeight::BOLD).child(letter)
}

/// A short word about something, in a quiet pill.
pub(crate) fn badge(text: impl Into<SharedString>, cx: &App) -> Div {
  let palette = colors(cx);
  div()
    .flex_none()
    .px_2()
    .py_0p5()
    .rounded_full()
    .bg(palette.surface_alt)
    .text_color(palette.text_secondary)
    .text_size(FONT_SIZE_SM)
    .font_weight(FontWeight::MEDIUM)
    .child(text.into())
}

/// What a list shows while it holds nothing: the page's icon over a few words.
pub(crate) fn empty(mark: Mark, text: &'static str, cx: &App) -> Empty {
  Empty::new().header(
    EmptyHeader::new()
      .media(EmptyMedia::new().child(tile(mark, cx)))
      .title(EmptyTitle::new().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(text)),
  )
}
