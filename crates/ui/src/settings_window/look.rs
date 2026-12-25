//! The colored marks of Settings: the hues pages and rows are told apart by, the square that holds an icon in one of them, the small
//! badge of a state and the place a list says it is empty.

use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    empty::{Empty, EmptyHeader, EmptyMedia, EmptyTitle},
    ActiveTheme as _, Icon,
  },
  *,
};

/// A hue of Settings. Each is taken from the theme, so it follows the palette and the appearance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tint {
  Blue,
  Green,
  Yellow,
  Orange,
  Red,
  Purple,
  Cyan,
  Gray,
}

impl Tint {
  /// The color of the hue in the current theme.
  pub(crate) fn color(self, cx: &App) -> Hsla {
    let palette = colors(cx);
    match self {
      Self::Blue => cx.theme().blue,
      Self::Green => palette.new,
      Self::Yellow => palette.modified,
      Self::Orange => palette.activity_accent,
      Self::Red => palette.deleted,
      Self::Purple => cx.theme().magenta,
      Self::Cyan => cx.theme().cyan,
      Self::Gray => palette.text_secondary,
    }
  }

  /// A hue for something known only by its name, so that the same name always gets the same one.
  pub(crate) fn of(name: &str) -> Self {
    const HUES: [Tint; 6] = [Tint::Blue, Tint::Purple, Tint::Green, Tint::Orange, Tint::Cyan, Tint::Yellow];
    HUES[name.bytes().fold(0usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte as usize)) % HUES.len()]
  }
}

/// The mark at the start of a row: an icon and the hue it is drawn in.
pub(crate) type Mark = (&'static str, Tint);

/// The soft fill behind something drawn in `color`.
fn wash(color: Hsla) -> Hsla {
  color.opacity(0.15)
}

/// The colored square that holds an icon.
pub(crate) fn tile(icon: impl Into<SharedString>, tint: Tint, cx: &App) -> Div {
  let color = tint.color(cx);
  div()
    .flex_none()
    .size_8()
    .rounded_lg()
    .bg(wash(color))
    .flex()
    .items_center()
    .justify_center()
    .child(Icon::empty().path(icon.into()).size_4().text_color(color))
}

/// The colored square that holds the first letter of a name, for things that have no icon of their own.
pub(crate) fn letter_tile(name: &str, cx: &App) -> Div {
  let color = Tint::of(name).color(cx);
  let letter: String = name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
  div()
    .flex_none()
    .size_8()
    .rounded_lg()
    .bg(wash(color))
    .text_color(color)
    .flex()
    .items_center()
    .justify_center()
    .font_weight(FontWeight::BOLD)
    .child(letter)
}

/// A short word about the state of something, in a pill of its hue.
pub(crate) fn badge(text: impl Into<SharedString>, tint: Tint, cx: &App) -> Div {
  let color = tint.color(cx);
  div()
    .flex_none()
    .px_2()
    .py_0p5()
    .rounded_full()
    .bg(wash(color))
    .text_color(color)
    .text_size(FONT_SIZE_SM)
    .font_weight(FontWeight::MEDIUM)
    .child(text.into())
}

/// What a list shows while it holds nothing: the page's icon over a few words.
pub(crate) fn empty(mark: Mark, text: &'static str, cx: &App) -> Empty {
  Empty::new().header(
    EmptyHeader::new()
      .media(EmptyMedia::new().child(tile(mark.0, mark.1, cx)))
      .title(EmptyTitle::new().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(text)),
  )
}
