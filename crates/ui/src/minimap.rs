//! An overview of the editor buffer that shares the editor's scroll position.

use gpui_kit::{
  base::input::DisplayPoint,
  component::input::{EditorState, InputEvent},
  component::{ActiveTheme as _, Theme},
  *,
};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

const EDIT_DEBOUNCE: Duration = Duration::from_millis(90);
const MAX_LINE_STEP_REMS: f32 = 0.16;
const MAX_FONT_SIZE_REMS: f32 = 0.125;

/// The least height of the slider, in rems, so that a long file does not shrink it to a sliver that is hard to see and to grab.
const MIN_SLIDER_REMS: f32 = 3.;

mod outline;

pub(crate) use outline::line_styles;
use outline::{line_text, sample, Line, MAX_SAMPLES};

/// Tracks the reduced document preview and its relation to the editor viewport.
pub(crate) struct Minimap {
  editor: Entity<EditorState>,
  lines: Arc<[Line]>,
  git_changes: Arc<[ws_git::editor_diff::EditorChange]>,
  language: &'static str,
  drag_anchor: Rc<Cell<Option<Pixels>>>,
  /// Remember the laid-out fold limit so a layout change is corrected only once.
  fold_limit: Rc<Cell<Option<Pixels>>>,
  /// Refresh the cached sample using the current editor contents and viewport.
  refresh: Option<Task<()>>,
  _changes: Subscription,
  _theme: Subscription,
}

impl Minimap {
  /// Update the diff marks visible beside the sampled source lines.
  pub fn set_git_changes(&mut self, changes: &[ws_git::editor_diff::EditorChange], cx: &mut Context<Self>) {
    self.git_changes = Arc::from(changes);
    cx.notify();
  }

  /// Attach a minimap to its editor and prepare the initial line sample.
  pub fn new(editor: Entity<EditorState>, language: &'static str, cx: &mut Context<Self>) -> Self {
    let changes = cx.subscribe(&editor, |this: &mut Self, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        this.refresh(true, cx);
      }
    });
    let theme = cx.observe_global::<Theme>(|this, cx| this.refresh(true, cx));
    let mut minimap = Self {
      editor,
      language,
      lines: Arc::default(),
      git_changes: Arc::default(),
      drag_anchor: Rc::default(),
      fold_limit: Rc::default(),
      refresh: None,
      _changes: changes,
      _theme: theme,
    };
    minimap.refresh(false, cx);
    minimap
  }

  /// Refresh the cached sample using the current editor contents and viewport.
  fn refresh(&mut self, debounce: bool, cx: &mut Context<Self>) {
    let text = self.editor.read(cx).text().clone();
    let language = self.language;
    let theme = cx.theme().highlight_theme.clone();
    let background = cx.background_executor().clone();
    self.refresh = Some(cx.spawn(async move |this, cx| {
      if debounce {
        background.timer(EDIT_DEBOUNCE).await;
      }
      let lines = background.spawn(async move { sample(&text, language, &theme) }).await;
      let _ = this.update(cx, |this, cx| {
        this.lines = lines;
        this.refresh = None;
        cx.notify();
      });
    }));
  }
}

/// Map the folded editor and its viewport to one minimap scale.
struct Geometry {
  rows: usize,
  step: Pixels,
  viewport: Pixels,
  line_height: Pixels,
  scroll_limit: Pixels,
  folded_limit: Option<Pixels>,
  /// The height of the track the slider moves in, and the least height the slider has in it.
  track: Pixels,
  min_slider: Pixels,
}

impl Geometry {
  /// Use the displayed row count and retain the editor's normal end-of-file padding.
  fn new(editor: &EditorState, track: Bounds<Pixels>, window: &Window) -> Option<Self> {
    let line_height = editor.line_height().filter(|height| *height > Pixels::ZERO)?;
    let viewport = editor.input_bounds().size.height;
    let rows = editor.display_map().display_row_count();
    let folded_limit = folded_scroll_limit(editor, viewport, line_height);
    let scroll_limit = folded_limit.unwrap_or_else(|| (px(editor.content_height_f64() as f32) - viewport).max(Pixels::ZERO));
    let extent = ((viewport + scroll_limit) / line_height).max(rows as f32).max(1.);
    let step = (track.size.height / extent).min(window.rem_size() * MAX_LINE_STEP_REMS);
    Some(Self {
      rows,
      step,
      viewport,
      line_height,
      scroll_limit,
      folded_limit,
      track: track.size.height,
      min_slider: window.rem_size() * MIN_SLIDER_REMS,
    })
  }

  /// Express editor-space distances in the same units as the preview rows.
  fn scale(&self, distance: Pixels) -> Pixels {
    self.step * (distance / self.line_height)
  }

  /// Position the viewport over the displayed rows it actually covers.
  fn indicator(&self, editor: &EditorState) -> (Pixels, Pixels) {
    // A slider that would be thinner than the least height is made that tall, and kept inside the track.
    let height = self.scale(self.viewport).max(self.min_slider.min(self.track));
    let top = self.scale((-editor.scroll_offset().y).clamp(Pixels::ZERO, self.scroll_limit)).min((self.track - height).max(Pixels::ZERO));
    (top, height)
  }

  /// Convert a minimap gesture to a bounded editor position.
  fn scroll(&self, editor: &Entity<EditorState>, position: Pixels, cx: &mut App) {
    if self.step > Pixels::ZERO {
      let offset = (self.line_height * (position / self.step)).clamp(Pixels::ZERO, self.scroll_limit);
      editor.update(cx, |editor, cx| editor.set_scroll_y_f64(-f64::from(f32::from(offset)), cx));
    }
  }
}

/// Mirror the Kit's end padding with the displayed row count while a fold hides rows.
pub(crate) fn folded_scroll_limit(editor: &EditorState, viewport: Pixels, line_height: Pixels) -> Option<Pixels> {
  let map = editor.display_map();
  if map.folded_ranges().is_empty() {
    return None;
  }
  let bottom_padding = (viewport / 2.).max(line_height * 3.);
  Some((line_height * map.display_row_count() + bottom_padding - viewport).max(Pixels::ZERO))
}

/// Apply a newly shortened layout limit once, after the editor has painted its new fold projection.
fn reconcile_fold_limit(editor: &Entity<EditorState>, limit: Pixels, window: &mut Window, cx: &mut App) {
  let limit = -f64::from(f32::from(limit));
  if editor.read(cx).scroll_y_f64() < limit {
    let editor = editor.clone();
    window.defer(cx, move |_, cx| {
      let state = editor.read(cx);
      if state
        .line_height()
        .and_then(|height| folded_scroll_limit(state, state.input_bounds().size.height, height))
        .is_some_and(|current| -f64::from(f32::from(current)) == limit)
        && state.scroll_y_f64() < limit
      {
        editor.update(cx, |editor, cx| editor.set_scroll_y_f64(limit, cx));
      }
    });
  }
}

/// Consume a wheel packet that would overshoot a folded document before the Kit moves the viewport.
fn bound_folded_wheel(editor: &Entity<EditorState>, event: &ScrollEvent, cx: &mut App) {
  let state = editor.read(cx);
  let bounds = state.input_bounds();
  let Some(line_height) = state.line_height().filter(|_| bounds.contains(&event.position)) else { return };
  let Some(limit) = folded_scroll_limit(state, bounds.size.height, line_height) else { return };
  let delta = event.delta.pixel_delta(line_height);
  let current = state.scroll_y_f64();
  let limit_y = -f64::from(f32::from(limit));
  // Pass through horizontal and upward gestures, including the first upward packet at the bottom.
  if delta.y >= Pixels::ZERO || current + f64::from(f32::from(delta.y)) >= limit_y {
    return;
  }
  let offset = point(state.scroll_offset().x + delta.x, -limit);
  if (current - limit_y).abs() > f64::EPSILON || delta.x != Pixels::ZERO {
    editor.update(cx, |editor, cx| editor.set_scroll_offset(offset, cx));
  }
  cx.stop_propagation();
}

impl Render for Minimap {
  /// Draw the cached source sample, Git marks, and scroll indicator.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = crate::theme::colors(cx);
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let hit_bounds = bounds.clone();
    let editor = self.editor.clone();
    let drag_anchor = self.drag_anchor.clone();
    let fold_limit = self.fold_limit.clone();
    let pointer_editor = editor.clone();
    let pointer_anchor = drag_anchor.clone();
    let lines = self.lines.clone();
    let git_changes = self.git_changes.clone();

    div()
      .id("editor-minimap")
      .relative()
      .h_full()
      .w(rems(7.))
      .flex_none()
      .border_l_1()
      .border_color(palette.border)
      .bg(crate::theme::surface(palette.background, cx))
      .cursor_default()
      .on_mouse_down(MouseButton::Left, move |event, window, cx| {
        let Some(bounds) = hit_bounds.get().filter(|bounds| bounds.size.height > Pixels::ZERO) else { return };
        let editor = pointer_editor.read(cx);
        let Some(geometry) = Geometry::new(editor, bounds, window).filter(|geometry| geometry.scroll_limit > Pixels::ZERO) else { return };
        let (top, height) = geometry.indicator(editor);
        let position = event.position.y - bounds.origin.y;
        let inside = (top..=top + height).contains(&position);
        let anchor = if inside { position - top } else { height / 2. };
        pointer_anchor.set(Some(anchor));
        if !inside {
          geometry.scroll(&pointer_editor, position - anchor, cx);
        }
        cx.stop_propagation();
      })
      .child(
        canvas(
          move |area, _, _| bounds.set(Some(area)),
          move |area, _, window, cx| {
            if area.size.height <= Pixels::ZERO {
              return;
            }
            let inset = window.rem_size() * 0.25;
            // The editor paints before the minimap, so use its current layout and scroll offset.
            let Some(geometry) = Geometry::new(editor.read(cx), area, window) else { return };
            let limit = geometry.folded_limit;
            let limit_changed = fold_limit.replace(limit) != limit;
            if let Some(limit) = limit.filter(|_| limit_changed) {
              reconcile_fold_limit(&editor, limit, window, cx);
            }
            let wheel_editor = editor.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
              if phase == DispatchPhase::Capture {
                bound_folded_wheel(&wheel_editor, event, cx);
              }
            });
            let samples = geometry.rows.min(MAX_SAMPLES);
            let font_size = (geometry.step * geometry.rows as f32 / samples.max(1) as f32).min(window.rem_size() * MAX_FONT_SIZE_REMS);
            let mono_font = font(cx.theme().mono_font_family.clone());
            let clip = Bounds::new(point(area.origin.x + inset, area.origin.y), size(area.size.width - inset * 2., area.size.height));
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
              let mut runs = Vec::new();
              // Sample the display projection so folded source lines never enter the preview.
              for index in 0..samples {
                let state = editor.read(cx);
                let map = state.display_map();
                let display_row = index * geometry.rows / samples;
                if map.is_spacer_row(display_row) {
                  continue;
                }
                let position = map.display_pos_to_buffer_pos(DisplayPoint::new(display_row, 0));
                let cached = lines.binary_search_by_key(&position.line, |line| line.row).ok().filter(|_| position.col == 0).map(|i| &lines[i]);
                let text = cached.map_or_else(|| line_text(state.text(), position.line, position.col), |line| line.text.clone());
                if text.is_empty() {
                  continue;
                }
                runs.clear();
                let colors = cached.map_or(&[][..], |line| line.colors.as_slice());
                runs.extend(colors.iter().map(|(len, color)| TextRun {
                  len: *len,
                  font: mono_font.clone(),
                  color: color.unwrap_or(palette.text_secondary),
                  background_color: None,
                  underline: None,
                  strikethrough: None,
                }));
                if runs.is_empty() {
                  runs.push(TextRun {
                    len: text.len(),
                    font: mono_font.clone(),
                    color: palette.text_secondary,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                  });
                }
                let shaped = window.text_system().shape_line(text, font_size, &runs, None);
                let origin = point(clip.origin.x, clip.origin.y + geometry.step * display_row);
                let _ = shaped.paint(origin, font_size, TextAlign::Left, None, window, cx);
              }
            });

            // Project Git markers onto the same rows, including changes inside folds.
            let state = editor.read(cx);
            let map = state.display_map();
            let map_height = geometry.step * geometry.rows;
            let mark_width = inset / 2.;
            let last_line = map.buffer_line_count().saturating_sub(1);
            for change in git_changes.iter() {
              let start = map.buffer_line_to_display_row(change.lines.start.min(last_line));
              let end_line = change.lines.end.saturating_sub(1).clamp(change.lines.start.min(last_line), last_line);
              let end = map.buffer_line_to_display_row_range(end_line).map_or_else(|| map.buffer_line_to_display_row(end_line) + 1, |rows| rows.end);
              let top = geometry.step * start;
              let thickness = (geometry.step * end.saturating_sub(start)).max(mark_width);
              let origin = point(area.origin.x, area.origin.y + top.min((map_height - thickness).max(Pixels::ZERO)));
              window.paint_quad(fill(Bounds::new(origin, size(mark_width, thickness)), crate::editor::git_changes::change_color(change, cx)));
            }
            if geometry.scroll_limit > Pixels::ZERO {
              let (top, height) = geometry.indicator(state);
              let origin = point(area.origin.x + inset, area.origin.y + top);
              let size = size(area.size.width - inset * 2., height);
              // The reference minimap slider and scrollbar thumb use the same idle color.
              window.paint_quad(quad(
                Bounds::new(origin, size),
                inset,
                palette.scrollbar_thumb,
                Pixels::ZERO,
                transparent_black(),
                BorderStyle::default(),
              ));
            }

            let anchor = drag_anchor.clone();
            let editor = editor.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
              if phase != DispatchPhase::Capture {
                return;
              }
              if event.pressed_button == Some(MouseButton::Left) {
                if let Some(anchor) = anchor.get() {
                  geometry.scroll(&editor, event.position.y - area.origin.y - anchor, cx);
                }
              } else {
                anchor.set(None);
              }
            });
            let anchor = drag_anchor.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
              if phase == DispatchPhase::Capture && event.button == MouseButton::Left && anchor.take().is_some() {
                window.refresh();
              }
            });
          },
        )
        .absolute()
        .size_full(),
      )
  }
}
