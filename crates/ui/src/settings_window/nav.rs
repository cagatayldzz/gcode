//! The list of pages at the left of Settings: a search over one flat list, every page one row under the name of its section.
//! Nothing folds, so each place is one click away, and the shown page is the only row with a fill: the pointer only tints.

use super::{look, Page, SettingsWindow, SECTIONS};
use crate::components::search_row;
use crate::strings::{tr, uppercase};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::Escape,
    scroll::ScrollableElement as _,
    v_flex, Icon, IconName, Sizable as _,
  },
  *,
};

/// The width of the list, which has nothing in it that would ask to be widened.
const WIDTH: Rems = Rems(17.);

/// One line of the list, flat so that a row can be brought into view by its position.
#[derive(Clone, Copy)]
enum Line {
  /// The name of a section, over its first page.
  Heading(&'static str),
  /// A page that can be chosen.
  Entry(Page),
}

/// The lines left by `query`: a section none of whose pages match is left out with its name.
fn lines(query: &str) -> Vec<Line> {
  SECTIONS
    .iter()
    .flat_map(|(heading, pages)| {
      let found: Vec<Line> = pages.iter().filter(|page| page.matches(query)).map(|page| Line::Entry(*page)).collect();
      let heading = (!found.is_empty()).then_some(Line::Heading(heading));
      heading.into_iter().chain(found)
    })
    .collect()
}

impl SettingsWindow {
  /// Brings the row of the shown page into view, for a page chosen by the keyboard or by a caller.
  pub(super) fn reveal_row(&self, cx: &App) {
    let shown = lines(&self.query(cx)).iter().position(|line| matches!(line, Line::Entry(page) if *page == self.page));
    if let Some(index) = shown {
      self.nav_scroll.scroll_to_item(index);
    }
  }

  /// The close button and the search field over the list of pages.
  pub(super) fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let lines = lines(&self.query(cx));
    let empty = lines.is_empty();
    let search = self.search.clone();
    let close = Button::new("settings-close")
      .ghost()
      .small()
      .icon(Icon::new(IconName::Close))
      .tooltip(tr("commonCloseEsc"))
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::CloseSettings), cx));
    let rows: Vec<AnyElement> = lines
      .into_iter()
      .enumerate()
      .map(|(index, line)| match line {
        // The room above a name, not below it, ties it to the pages it names.
        Line::Heading(heading) => div()
          .flex_none()
          .px_2()
          .pb_1()
          .when(index > 0, |line| line.pt_4())
          .text_size(FONT_SIZE_SM)
          .font_weight(FontWeight::SEMIBOLD)
          .text_color(palette.text_secondary)
          .child(uppercase(tr(heading)))
          .into_any_element(),
        Line::Entry(page) => self.nav_row(page, cx).into_any_element(),
      })
      .collect();
    v_flex()
      .flex_none()
      .w(WIDTH)
      .h_full()
      .bg(palette.rail)
      .border_r_1()
      .border_color(palette.border)
      // Closing sits in the top left corner, over the search, where the pointer starts in the list.
      .child(h_flex().flex_none().px_3().pt_3().child(close))
      .child(
        // The same bare row that heads the thread column, so searching looks alike in both.
        search_row(&self.search, cx)
          .mt_1()
          // Escape first empties a search that holds something; an empty one lets it close Settings.
          .on_action(move |_: &Escape, window, cx| {
            if search.read(cx).value().is_empty() {
              cx.propagate();
            } else {
              search.update(cx, |search, cx| search.clean(window, cx));
            }
          }),
      )
      .child(
        div()
          .flex_1()
          .min_h_0()
          .relative()
          .child(v_flex().id("settings-nav").size_full().overflow_y_scroll().track_scroll(&self.nav_scroll).p_3().gap_0p5().children(rows))
          .when(empty, |list| list.child(div().absolute().inset_0().child(look::empty("icons/search.svg", tr("findBarNoResults"), cx))))
          .vertical_scrollbar(&self.nav_scroll),
      )
  }

  /// One page of the list: its icon and name, filled while it is the shown one.
  fn nav_row(&self, page: Page, cx: &mut Context<Self>) -> Button {
    let palette = colors(cx);
    let shown = page == self.page;
    let (text, fill) = if shown { (palette.text, palette.explorer_selected) } else { (palette.text_secondary, transparent_black()) };
    // The shown row keeps its fill under the pointer; the others get the faint one of a hover.
    let style = ButtonCustomVariant::new(cx)
      .foreground(text)
      .hover_foreground(palette.text)
      .hover(if shown { fill } else { palette.hover })
      .active(palette.explorer_selected);
    Button::new(SharedString::from(format!("settings-page-{}", page.english())))
      .custom(style)
      .w_full()
      .flex_none()
      .when(shown, |row| row.bg(fill).font_weight(FontWeight::MEDIUM))
      .accessibility_label(page.label())
      .child(h_flex().w_full().gap_2().items_center().child(Icon::empty().path(page.icon())).child(page.label()))
      .on_click(cx.listener(move |this, _, _, cx| this.select(page, cx)))
  }
}
