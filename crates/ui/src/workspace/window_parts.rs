//! Parts of the window layout: the second group's terminals, the settings window and the tab row.

use super::{Workspace, TOOLBAR_HEIGHT};
use crate::components::{KeyboardStop as _, LARGE_MODAL_HEIGHT_SHARE, LARGE_MODAL_MAX_REMS, LARGE_MODAL_WIDTH_SHARE};
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{cell::Cell, rc::Rc};
impl Workspace {
  /// The terminals in the place of the second editor: a row with their tab and its close button, and the terminals under it.
  pub(super) fn render_split_terminal(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    // The group has a row of its own for the tabs of its surfaces.
    let tabs = self.second_surface_tabs(cx);
    v_flex()
      .size_full()
      .children(
        (!tabs.is_empty())
          .then(|| h_flex().flex_none().h_10().px_2().gap_1().items_center().border_b_1().border_color(palette.border).children(tabs)),
      )
      .child(div().flex_1().min_h_0().w_full().child(self.render_terminal_area(cx)))
      .into_any_element()
  }

  /// The tab of the terminals chosen into the second group: the mark, the name and a cross that closes them. The chosen tab is filled;
  /// the other is chosen by a click.
  pub(super) fn split_terminal_tab(&self, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let close = Button::new("split-terminal-close")
      .ghost()
      .xsmall()
      .icon(Icon::new(IconName::Close).text_color(muted))
      .tooltip(tr("commonCloseTheTerminal"))
      .on_click(cx.listener(|this, _, window, cx| this.hide_terminal(window, cx)));
    h_flex()
      .id("split-terminal-tab")
      .keyboard_row(cx)
      .aria_label("Terminal")
      .h_7()
      .px_2p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(active, |tab| tab.bg(crate::theme::raised(palette.surface_alt, cx)))
      .when(!active, |tab| tab.hover(|tab| tab.bg(palette.hover)))
      .on_click(cx.listener(|this, _, _, cx| {
        this.split_browser = None;
        this.second_device_active = false;
        cx.notify();
      }))
      .child(Icon::empty().path("icons/terminal.svg").size_4())
      .child(Label::new("Terminal").font_weight(FontWeight::SEMIBOLD))
      .child(close)
  }

  /// Settings in a window of their own over the dimmed workspace: the menu at the left, the page at the right and a button that closes
  /// them. A click on the dimmed area closes them too. The workspace under it keeps its place.
  pub(super) fn render_settings_modal(&self, menu: AnyElement, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let close = Button::new("settings-close")
      .ghost()
      .small()
      .icon(IconName::Close)
      .tooltip(tr("commonClose"))
      .accessibility_label(tr("windowPartsCloseSettings"))
      .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx)));
    // Drawn after everything else in the window, so that a terminal or a device under it cannot show through or over the window.
    deferred(
      div()
        .id("settings-modal")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        // The shade is a sibling of the window, so that a click in the window does not reach it.
        .child(
          div()
            .id("settings-shade")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(crate::theme::MODAL_SHADE))
            .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
        )
        .child(
          div()
            .relative()
            .w(relative(LARGE_MODAL_WIDTH_SHARE))
            .max_w(rems(LARGE_MODAL_MAX_REMS))
            .h(relative(LARGE_MODAL_HEIGHT_SHARE))
            .rounded_md()
            .border_1()
            .border_color(palette.border)
            // Solid whatever the window's opacity: a window over the window must not show the desktop through it.
            .bg(palette.background)
            .shadow_xl()
            .overflow_hidden()
            .occlude()
            .child(crate::settings::settings_split(menu, body, cx))
            .child(div().absolute().top_2().right_3().child(close)),
        ),
    )
    .with_priority(3)
    .into_any_element()
  }

  /// The row over the editor: its tabs when they are here.
  pub(super) fn render_tab_row(&self, with_tabs: bool, reviewing: bool, cx: &mut Context<Self>) -> AnyElement {
    h_flex().flex_none().w_full().child(self.render_tab_row_rest(with_tabs, reviewing, cx)).into_any_element()
  }

  /// Measures the left edge of the element it is placed over into `cell`, and draws again when it moves.
  pub(super) fn edge_probe_left(&self, cell: &Rc<Cell<Pixels>>, cx: &mut Context<Self>) -> impl IntoElement {
    let edge = cell.clone();
    let workspace = cx.entity();
    canvas(
      move |bounds, window, _| {
        if edge.get() != bounds.left() {
          edge.set(bounds.left());
          let workspace = workspace.clone();
          window.on_next_frame(move |_, cx| workspace.update(cx, |_, cx| cx.notify()));
        }
      },
      |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }

  /// Measures the right edge of the element it is placed over, so the line in the title band lands on the sidebar's real edge.
  pub(super) fn edge_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let edge = self.sidebar_edge.clone();
    let workspace = cx.entity();
    canvas(
      move |bounds, window, _| {
        if edge.get() != bounds.right() {
          edge.set(bounds.right());
          // The band was already drawn with the old edge: draw once more with the new one.
          let workspace = workspace.clone();
          window.on_next_frame(move |_, cx| workspace.update(cx, |_, cx| cx.notify()));
        }
      },
      |_, _, _, _| {},
    )
    // From the corner of the box, whatever padding the box has: the edge measured is the box's own.
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }

  /// The rest of the row: the editor's tabs, or a plain stretch with a line under it when they are not here.
  pub(super) fn render_tab_row_rest(&self, with_tabs: bool, reviewing: bool, cx: &mut Context<Self>) -> AnyElement {
    let tabs = with_tabs.then(|| self.editor_panel.update(cx, |panel, cx| if reviewing { panel.detached_tabs(cx) } else { panel.lifted_tabs(cx) }));
    let border = colors(cx).border;
    match tabs {
      Some(tabs) => div()
        .id("tab-row")
        .flex_1()
        .min_w_0()
        .child(tabs)
        // Under Changes, choosing a tab goes back to the files.
        .when(reviewing, |row| row.on_click(cx.listener(|this, _, window, cx| this.show_code(window, cx))))
        .into_any_element(),
      None => div().flex_1().h(TOOLBAR_HEIGHT).border_b_1().border_color(border).into_any_element(),
    }
  }
}
