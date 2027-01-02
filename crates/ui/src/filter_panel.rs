//! The panel behind the funnel at the end of a search field, shared by the thread column and the inbox. It is drawn like the
//! project menu rather than the system's menu, so it stays open while several choices are made.

use crate::{
  strings::tr,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
  workspace::MENU_GAP,
};
use gpui_kit::component::{
  button::{Button, ButtonVariants as _},
  h_flex,
  label::Label,
  popover::Popover,
  scroll::ScrollableElement as _,
  separator::Separator,
  v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// How wide a filter's panel is: its rows are an icon, a short name and a tick.
const FILTER_WIDTH: Pixels = px(216.);

/// The funnel and its panel, whose rows are asked for again on every frame. The funnel is tinted while `filtering`, which says
/// that a choice changes what is listed.
pub(crate) fn filter_popover(
  popover_id: &'static str,
  trigger_id: &'static str,
  panel_id: &'static str,
  filtering: bool,
  rows: impl Fn(&mut App) -> Vec<AnyElement> + 'static,
  cx: &App,
) -> Popover {
  let tint = if filtering { cx.theme().primary } else { cx.theme().muted_foreground };
  let trigger = Button::new(trigger_id)
    .ghost()
    .small()
    .cursor_pointer()
    .icon(Icon::empty().path("icons/funnel.svg").text_color(tint))
    .tooltip(tr("commonFilter"))
    .accessibility_label(tr("commonFilter"));
  // The Kit's popover keeps whether it is open and closes on a click outside and on Escape. Its right edge is the funnel's,
  // since the funnel ends a search field.
  Popover::new(popover_id).appearance(false).anchor(Anchor::TopRight).trigger(trigger).content(move |_, window, cx| {
    // The content is rebuilt with each frame, so the ticks follow every choice made while it is open.
    let room = window.viewport_size().height * 0.8;
    let rows = rows(cx);
    div()
      .id(panel_id)
      .test_support()
      .occlude()
      .mt(MENU_GAP)
      .w(FILTER_WIDTH)
      .bg(colors(cx).background)
      .border_1()
      .border_color(cx.theme().border)
      .rounded_md()
      .shadow_lg()
      .overflow_hidden()
      // A short window scrolls the rows instead of cutting them off.
      .child(div().id("filter-panel-list").max_h(room).overflow_y_scrollbar().child(v_flex().py_1().children(rows)))
  })
}

/// A row that makes a choice when it is pressed: its icon, its name and, at the right end, a tick while it is chosen.
pub(crate) fn filter_choice(
  id: impl Into<SharedString>,
  icon: Icon,
  words: impl Into<SharedString>,
  chosen: bool,
  press: impl Fn(&mut App) + 'static,
  cx: &App,
) -> AnyElement {
  let palette = colors(cx);
  let (selected, selected_hover, hover) = (palette.selected, palette.selected_hover, palette.hover);
  let words: SharedString = words.into();
  h_flex()
    .id(id.into())
    .test_support()
    .aria_label(words.clone())
    .h_7()
    .gap_2()
    .px_2p5()
    .items_center()
    .text_size(FONT_SIZE)
    .cursor_pointer()
    .when(chosen, |row| row.bg(selected))
    .hover(move |row| row.bg(if chosen { selected_hover } else { hover }))
    .child(icon.size_3p5().flex_none())
    .child(Label::new(words).flex_1().min_w_0().truncate())
    .when(chosen, |row| row.child(Icon::new(IconName::Check).size_3p5().flex_none()))
    .on_click(move |_, _, cx| press(cx))
    .into_any_element()
}

/// The heading of a group of rows, under a line that parts it from the group before.
pub(crate) fn filter_heading(words: &'static str, cx: &App) -> AnyElement {
  v_flex()
    .child(Separator::horizontal().my_1())
    .child(Label::new(words).px_2p5().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground))
    .into_any_element()
}
