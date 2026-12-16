//! Inline blame: who last changed the line with the cursor, written after its text. It is painted over the editor after its
//! layout, so it takes no room and never moves the text.

use gpui_kit::{
  component::{input::EditorState, ActiveTheme as _, RopeExt as _},
  *,
};

/// The space between the end of the line and the note.
const GAP: Pixels = px(32.);

/// The note painted after the end of `row` of the editor; nothing is drawn while that line is out of view.
pub(crate) fn annotation(editor: Entity<EditorState>, row: u32, note: SharedString) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, _, window, cx| {
      let state = editor.read(cx);
      let text = state.text();
      if row as usize >= text.lines_len() {
        return;
      }
      let end = text.line_end_offset(row as usize);
      let Some(place) = state.range_to_bounds(&(end..end)) else { return };
      let theme = cx.theme();
      let size = theme.mono_font_size;
      let run = TextRun {
        len: note.len(),
        font: font(theme.mono_font_family.clone()),
        color: theme.muted_foreground.opacity(0.7),
        background_color: None,
        underline: None,
        strikethrough: None,
      };
      let shaped = window.text_system().shape_line(note.clone(), size, &[run], None);
      let origin = point(place.origin.x + GAP, place.origin.y);
      window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let _ = shaped.paint(origin, place.size.height, TextAlign::Left, None, window, cx);
      });
    },
  )
  .absolute()
  .top_0()
  .left_0()
  .size_full()
}
