//! Sticky scroll: the lines that open the blocks around the first visible line, drawn over the top of the editor so that the
//! function or type being read stays named. A click on one scrolls to it.

use crate::theme::colors;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{input::EditorState, ActiveTheme as _},
  *,
};

/// The headers over one editor.
pub(crate) struct StickyScroll {
  editor: Entity<EditorState>,
  /// The first visible line the headers were last worked out for.
  first: usize,
  /// The header lines with their line numbers, outermost first.
  headers: Vec<(usize, SharedString)>,
  _observe: Subscription,
}

impl StickyScroll {
  /// Follow the editor: each change or scroll of it redraws the headers' place.
  pub(crate) fn new(editor: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
    let observe = cx.observe(&editor, |this, _, cx| {
      // The text may have changed under the same first line, so the headers are read again.
      let first = this.first;
      this.update_headers(first, cx);
    });
    Self { editor, first: 0, headers: Vec::new(), _observe: observe }
  }

  /// Read the headers for a first visible line, and redraw when they differ.
  fn update_headers(&mut self, first: usize, cx: &mut Context<Self>) {
    self.first = first;
    let headers = if first == 0 {
      Vec::new()
    } else {
      let text = self.editor.read(cx).text().to_string();
      let lines: Vec<&str> = text.lines().collect();
      ws_index::scopes::enclosing_lines(&lines, first).into_iter().map(|line| (line, SharedString::from(lines[line].to_owned()))).collect()
    };
    if headers != self.headers {
      self.headers = headers;
      cx.notify();
    }
  }

  /// Scroll the editor so that a header's own line is at the top.
  fn reveal(&mut self, line: usize, cx: &mut Context<Self>) {
    self.editor.update(cx, |editor, cx| {
      if let Some(height) = editor.line_height() {
        editor.set_scroll_y_f64(-f64::from(f32::from(height)) * line as f64, cx);
      }
    });
  }
}

impl Render for StickyScroll {
  /// The header rows, and a probe that notices after layout which line is now first.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme();
    let (font, size) = (theme.mono_font_family.clone(), theme.mono_font_size);
    let (this, editor, shown) = (cx.weak_entity(), self.editor.clone(), self.first);
    // The editor paints first, so its last layout is the one on screen; a change is applied after this frame.
    let probe = canvas(
      |_, _, _| {},
      move |_, _, window, cx| {
        let first = editor.read(cx).visible_row_range().map_or(0, |range| range.start);
        if first != shown {
          let this = this.clone();
          window.defer(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| {
              this.update_headers(first, cx);
              cx.notify();
            });
          });
        }
      },
    )
    .size_0();
    let rows = self.headers.iter().map(|(line, text)| {
      let line = *line;
      div()
        .id(("sticky-line", line))
        .w_full()
        .px_3()
        .whitespace_nowrap()
        .overflow_hidden()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        .on_click(cx.listener(move |this, _, _, cx| this.reveal(line, cx)))
        .child(text.clone())
    });
    div()
      .absolute()
      .top_0()
      .left_0()
      .right_0()
      .font_family(font)
      .text_size(size)
      .when(!self.headers.is_empty(), |bar| bar.bg(palette.background).border_b_1().border_color(palette.border))
      .children(rows)
      .child(probe)
  }
}
