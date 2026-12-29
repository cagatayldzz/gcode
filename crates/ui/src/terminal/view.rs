//! Draws the screen of a shell and routes pointer events to it.

use super::{
  cell_at, clamped_cell, color, is_web_link, palette, report_mouse, Terminal, TerminalScroll, BLOCK_BAR, BLOCK_LINE, FONT_SIZE, LINE_HEIGHT,
  LINK_UNDERLINE_OFFSET, LINK_UNDERLINE_THICKNESS, PADDING,
};
use crate::menu::MenuOnRightClick as _;
use crate::strings::tr;
use crate::{
  selection::{extend_selection, word_range},
  theme::colors,
  ClearBuffer, ClosePane, CopySelection, NewTerminal, PasteClipboard, RestartPane, SplitDown, SplitRight,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{input::SelectAll, menu::PopupMenuItem, scroll::ScrollableElement as _, ActiveTheme as _},
  *,
};
use std::rc::Rc;
use unicode_width::UnicodeWidthChar as _;
use ws_terminal::{dropped_paths, encode_key, paste_bytes, CursorShape, MouseAction, MouseButton as TermButton, Palette, Snapshot};

/// Build the terminal session's color palette from the selected application theme.
pub(super) fn palette_for(cx: &App) -> Palette {
  palette(cx)
}

/// Convert a terminal snapshot into the runs consumed by the renderer.
pub(super) fn rows(snapshot: &Snapshot, base: &Font) -> impl IntoElement {
  let bold = Font { weight: FontWeight::BOLD, ..base.clone() };
  let italic = Font { style: FontStyle::Italic, ..base.clone() };
  let bold_italic = Font { weight: FontWeight::BOLD, style: FontStyle::Italic, ..base.clone() };
  let lines = snapshot.lines.iter().enumerate().map(|(index, spans)| {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans.iter() {
      text.push_str(&span.text);
      let foreground = color(span.foreground);
      runs.push(TextRun {
        len: span.text.len(),
        font: match (span.bold, span.italic) {
          (true, true) => bold_italic.clone(),
          (true, false) => bold.clone(),
          (false, true) => italic.clone(),
          (false, false) => base.clone(),
        },
        color: foreground,
        background_color: span.background.map(color),
        underline: span.underline.then(|| UnderlineStyle { thickness: px(1.), color: Some(foreground), wavy: false }),
        strikethrough: span.strikeout.then(|| StrikethroughStyle { thickness: px(1.), color: Some(foreground) }),
      });
    }
    div()
      .id(("line", index))
      .h(LINE_HEIGHT)
      .w_full()
      .flex_shrink_0()
      .overflow_hidden()
      .whitespace_nowrap()
      .child(StyledText::new(text).with_runs(runs))
  });
  div().w_full().children(lines)
}

impl Render for Terminal {
  /// Draw the latest grid snapshot and attach keyboard, pointer, and scroll interactions.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.awaiting_draw = false;
    let palette = palette(cx);
    self.session.set_palette(palette.clone());
    let snapshot = Rc::new(self.session.snapshot(&palette));
    let font = font(cx.theme().mono_font_family.clone());
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell_width_px = text_system.advance(font_id, FONT_SIZE, 'm').map(|size| size.width).unwrap_or(FONT_SIZE * 0.6);
    let cell_width = f32::from(cell_width_px);
    let session = self.session.clone();
    let content_bounds = self.content_bounds.clone();
    let lent = self.lent.clone();
    let columns = snapshot.columns;
    let line_count = snapshot.lines.len();
    let selection = self.selection;
    let selection_color = cx.theme().selection;
    let reporting = self.session.modes().mouse_reporting();
    let focused = self.focus_handle.is_focused(window);
    let scroll_handle = TerminalScroll {
      session: self.session.clone(),
      bounds: self.content_bounds.clone(),
      history: snapshot.history_size,
      scrolled: snapshot.scrolled,
    };
    let has_scrollbar = snapshot.history_size > 0;
    let link_cell = (self.hovered && window.is_window_active() && window.modifiers().secondary(cx))
      .then(|| content_bounds.get().and_then(|bounds| cell_at(bounds, window.mouse_position(), cell_width)))
      .flatten();
    let hovered_link = link_cell.and_then(|(line, column)| {
      let (target, start, end) = snapshot.link_range_at(line, column)?;
      is_web_link(&target).then_some((line, start, end))
    });
    let clicked_snapshot = snapshot.clone();
    let drag_owner = cx.entity().downgrade();

    div()
      .id("terminal")
      .key_context("Terminal")
      .track_focus(&self.focus_handle)
      .on_key_down(cx.listener(Self::on_key_down))
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
        let text = dropped_paths(paths.paths().iter().map(|path| path.as_path()));
        this.session.write(paste_bytes(&text, this.session.modes().bracketed_paste));
        this.focus_handle.focus(window, cx);
        this.selection = None;
        cx.notify();
      }))
      .on_action(cx.listener(|this, _: &CopySelection, _, cx| this.copy(cx)))
      // The same action as in text fields, so the Edit menu's Select All reaches the shell too.
      .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
      .on_action(cx.listener(|this, _: &PasteClipboard, _, cx| this.paste(cx)))
      .on_action(cx.listener(|this, _: &ClearBuffer, _, cx| this.clear(cx)))
      // A right click puts the keyboard in this shell, so the menu's Copy, Paste and Clear act on it.
      .on_mouse_down(MouseButton::Right, cx.listener(|this, _: &MouseDownEvent, window, cx| this.focus_handle.focus(window, cx)))
      .relative()
      .size_full()
      .overflow_hidden()
      // The computer's own terminal is a page of the rail; a project's shells are part of the content and take its fill.
      .bg(crate::theme::surface(if self.on_rail { colors(cx).rail } else { color(palette.background) }, cx))
      .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
      .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
        this.hovered = *hovered;
        cx.notify();
      }))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
          this.focus_handle.focus(window, cx);
          this.selection_dragging = false;
          this.selection_scroll = None;
          let modes = this.session.modes();
          let Some(bounds) = this.content_bounds.get() else { return };
          if modes.mouse_reporting() && !event.modifiers.shift && !event.modifiers.secondary(cx) {
            // The program follows the mouse itself; holding Shift selects text instead.
            let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
            this.selection = None;
            this.mouse_button = Some(TermButton::Left);
            this.mouse_cell = Some(cell);
            report_mouse(&this.session, modes, TermButton::Left, MouseAction::Press, cell, &event.modifiers);
            return;
          }
          let Some((line, column)) = cell_at(bounds, event.position, cell_width) else { return };
          if event.modifiers.secondary(cx) {
            if let Some(target) = clicked_snapshot.link_at(line, column).filter(|target| is_web_link(target)) {
              cx.open_url(&target);
              return;
            }
          }
          let viewport = this.session.snapshot(&palette_for(cx));
          let row = line.min(viewport.lines.len().saturating_sub(1));
          let position = (viewport.history_size - viewport.scrolled + row, column.min(viewport.columns));
          let text = viewport.line_text(row);
          let extend = event.modifiers.shift && event.click_count < 2;
          this.selection = if let (true, Some(selection)) = (extend, this.selection) {
            Some(extend_selection(&text, selection, position))
          } else if event.click_count < 2 {
            Some((position, position))
          } else if event.click_count >= 3 {
            let width = text.chars().map(|character| character.width().unwrap_or(0)).sum();
            Some(((position.0, 0), (position.0, width)))
          } else {
            word_range(&text, position.1).map(|(start, end)| ((position.0, start), (position.0, end)))
          };
          this.selection_dragging = this.selection.is_some();
          cx.notify();
        }),
      )
      .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
        let Some(bounds) = this.content_bounds.get() else { return };
        let cell = if event.modifiers.secondary(cx) { cell_at(bounds, event.position, cell_width) } else { None };
        if cell != link_cell {
          cx.notify();
        }
        if reporting && !this.selection_dragging && !event.modifiers.shift && (!event.modifiers.secondary(cx) || this.mouse_button.is_some()) {
          let modes = this.session.modes();
          let wanted = if this.mouse_button.is_some() { modes.mouse_drag || modes.mouse_motion } else { modes.mouse_motion };
          let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
          if wanted && this.mouse_cell != Some(cell) {
            this.mouse_cell = Some(cell);
            let (button, action) = match this.mouse_button {
              Some(button) => (button, MouseAction::Drag),
              None => (TermButton::None, MouseAction::Move),
            };
            report_mouse(&this.session, modes, button, action, cell, &event.modifiers);
          }
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseUpEvent, _, _| this.release_mouse(event.position, &event.modifiers, cell_width, (columns, line_count))),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseUpEvent, _, _| this.release_mouse(event.position, &event.modifiers, cell_width, (columns, line_count))),
      )
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
          this.focus_handle.focus(window, cx);
          if !this.session.modes().mouse_reporting() {
            this.paste(cx);
          }
        }),
      )
      .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
        this.scroll_remainder += f32::from(event.delta.pixel_delta(LINE_HEIGHT).y) / f32::from(LINE_HEIGHT);
        let lines = this.scroll_remainder.trunc();
        if lines == 0. {
          return;
        }
        this.scroll_remainder -= lines;
        let modes = this.session.modes();
        let (up, count) = (lines > 0., (lines.abs() as usize).min(20));
        if modes.mouse_reporting() && !event.modifiers.shift {
          // A program that follows the mouse scrolls itself.
          if let Some(bounds) = this.content_bounds.get() {
            let cell = clamped_cell(bounds, event.position, cell_width, columns, line_count);
            let button = if up { TermButton::WheelUp } else { TermButton::WheelDown };
            for _ in 0..count {
              report_mouse(&this.session, modes, button, MouseAction::Press, cell, &event.modifiers);
            }
          }
        } else if modes.alt_screen && modes.alternate_scroll {
          // Pagers and editors have no history; the wheel moves their cursor like the arrow keys.
          if let Some(bytes) = encode_key(if up { "up" } else { "down" }, None, Default::default(), modes.app_cursor) {
            for _ in 0..count {
              this.session.report(bytes.clone());
            }
          }
        } else if this.session.scroll(lines as i32) {
          // A held selection follows the pointer as the viewport moves under it.
          if this.selection_dragging {
            if let Some(bounds) = this.content_bounds.get() {
              this.extend_drag(bounds, event.position, cell_width, cx);
            }
          }
          cx.notify();
        }
      }))
      // Fits the PTY to the space this panel was given.
      .child(
        canvas(
          move |bounds, window, _| {
            content_bounds.set(Some(bounds));
            let columns = ((f32::from(bounds.size.width) - 2. * f32::from(PADDING)) / cell_width).floor().max(2.) as usize;
            let lines = ((f32::from(bounds.size.height) - 2. * f32::from(PADDING)) / f32::from(LINE_HEIGHT)).floor().max(1.) as usize;
            // A phone that follows the terminal has set the size it can show.
            if !lent.is_lent() && session.resize(columns, lines) {
              window.refresh();
            }
          },
          move |_, _, window, _| {
            // Capture movement even when the held pointer leaves the terminal hitbox.
            let owner = drag_owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
              if phase == DispatchPhase::Capture && owner.read_with(cx, |this, _| this.selection_dragging).unwrap_or(false) {
                let _ = owner.update(cx, |this, cx| this.drag_selection(event, cell_width, window, cx));
              }
            });
          },
        )
        .absolute()
        .size_full(),
      )
      .when(!reporting && hovered_link.is_none(), |this| this.cursor_text())
      .child(
        // Out of the flow, so the panel's size comes only from the space layout gives it.
        div()
          .absolute()
          .size_full()
          .overflow_hidden()
          .p(PADDING)
          .text_size(FONT_SIZE)
          .font_family(font.family.clone())
          .text_color(color(palette.foreground))
          .child(rows(&snapshot, &font)),
      )
      // A line above each command and a colored bar beside it show where one command's output ends and the next begins.
      .children(snapshot.blocks.iter().filter(|_| !self.session.modes().alt_screen).map(|block| {
        let theme = colors(cx);
        let color = match block.status {
          Some(0) => theme.new,
          Some(_) => theme.deleted,
          None => theme.modified,
        };
        let top = PADDING + LINE_HEIGHT * block.row as f32;
        div()
          .absolute()
          .top(top)
          .left_0()
          .right_0()
          .h(LINE_HEIGHT)
          .child(div().absolute().top_0().left(PADDING).right(PADDING).h(BLOCK_LINE).bg(cx.theme().border))
          .child(div().absolute().top_0().left(BLOCK_BAR).w(BLOCK_BAR).h_full().bg(color))
      }))
      .when_some(self.ssh.as_ref().and_then(|ssh| ssh.failure), |this, failure| this.child(self.ssh_notice(failure, cx)))
      .children(self.input_notice(cx))
      .when_some(selection, |this, (anchor, end)| {
        let (start, end) = if anchor < end { (anchor, end) } else { (end, anchor) };
        // Intersect the history selection with the visible rows before painting.
        let top = snapshot.history_size - snapshot.scrolled;
        this.children((start.0.max(top)..end.0.saturating_add(1).min(top + line_count)).filter_map(|row| {
          let line = row - top;
          let text_width: usize = snapshot.line_text(line).chars().map(|character| character.width().unwrap_or(0)).sum();
          let from = if row == start.0 { start.1 } else { 0 };
          let to = (if row == end.0 { end.1 } else { columns }).min(text_width);
          (to > from).then(|| {
            div()
              .absolute()
              .left(PADDING + cell_width_px * from as f32)
              .top(PADDING + LINE_HEIGHT * line as f32)
              .w(cell_width_px * (to - from) as f32)
              .h(LINE_HEIGHT)
              .bg(selection_color.opacity(0.4))
          })
        }))
      })
      .when_some(hovered_link, |this, (line, start, end)| {
        this.cursor_pointer().child(
          div()
            .absolute()
            .left(PADDING + cell_width_px * start as f32)
            .top(PADDING + LINE_HEIGHT * line as f32 + LINK_UNDERLINE_OFFSET)
            .w(cell_width_px * (end - start) as f32)
            .h(LINK_UNDERLINE_THICKNESS)
            .bg(color(palette.foreground)),
        )
      })
      .when_some(snapshot.cursor.filter(|cursor| focused && cursor.shape != CursorShape::Block), |this, cursor| {
        let (width, height, offset) = match cursor.shape {
          CursorShape::Beam => (px(2.), LINE_HEIGHT, px(0.)),
          _ => (cell_width_px, px(2.), LINE_HEIGHT - px(2.)),
        };
        this.child(
          div()
            .absolute()
            .left(PADDING + cell_width_px * cursor.column as f32)
            .top(PADDING + LINE_HEIGHT * cursor.line as f32 + offset)
            .w(width)
            .h(height)
            .bg(color(palette.foreground)),
        )
      })
      .when(has_scrollbar, |this| this.child(div().id("terminal-scrollbar").absolute().size_full().vertical_scrollbar(&scroll_handle)))
      .native_context_menu(
        {
          let focus = self.focus_handle.clone();
          move |menu, _, _| {
            menu
              // The rows act on the terminal that was right clicked.
              .action_context(focus.clone())
              .item(PopupMenuItem::new(tr("viewNewTab")).action(Box::new(NewTerminal)))
              .separator()
              .item(PopupMenuItem::new(tr("viewSplitPane")).action(Box::new(SplitRight)))
              .item(PopupMenuItem::new(tr("viewSplitPaneHorizontally")).action(Box::new(SplitDown)))
              .separator()
              .item(PopupMenuItem::new(tr("commonCopy")).action(Box::new(CopySelection)))
              .item(PopupMenuItem::new(tr("commonPaste")).action(Box::new(PasteClipboard)))
              .item(PopupMenuItem::new(tr("commonSelectAll")).action(Box::new(SelectAll)))
              .item(PopupMenuItem::new(tr("viewClearBuffer")).action(Box::new(ClearBuffer)))
              .separator()
              .item(PopupMenuItem::new(tr("viewRestartSession")).action(Box::new(RestartPane)))
              .item(PopupMenuItem::new(tr("commonClose")).action(Box::new(ClosePane)))
          }
        },
        cx,
      )
  }
}
