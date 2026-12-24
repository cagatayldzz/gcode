//! The breakpoints and the line each window's debugger stands on, and how the editor's gutter shows them. They belong to the
//! application, so every editor of a file shows the same marks.

use gpui_kit::base::input::{LineDecoration, LineDecorationProvider};
use gpui_kit::component::{input::EditorState, ActiveTheme as _};
use gpui_kit::*;
use std::{
  collections::HashMap,
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
};
use ws_debugger::{Breakpoints, Language};

actions!(
  app,
  [
    // Builds the test the editor's cursor is in and runs it under a debugger.
    DebugTestAtCursor,
    // Sets or removes a breakpoint on the cursor's line.
    ToggleBreakpoint,
    // Lets the stopped program go on.
    DebugContinue,
    // Stops the running program where it is.
    DebugPause,
    // Runs the current line.
    DebugStepOver,
    // Enters the function the current line calls.
    DebugStepInto,
    // Runs until the current function returns.
    DebugStepOut,
    // Ends the debugging session and closes its panel.
    DebugStop,
  ]
);

/// The marks of every file.
#[derive(Default)]
pub(crate) struct DebugMarks {
  pub breakpoints: Breakpoints,
  /// Where each window's debugger shows the program: the file and the line, counted from 0.
  pub current: HashMap<EntityId, (PathBuf, u32)>,
}

impl Global for DebugMarks {}

/// Changes the marks, tells their observers and repaints the editors.
pub(crate) fn update_marks(cx: &mut App, change: impl FnOnce(&mut DebugMarks)) {
  change(cx.default_global::<DebugMarks>());
  cx.refresh_windows();
}

/// Draws the marks of one file.
struct FileMarks(PathBuf);

impl LineDecorationProvider for FileMarks {
  /// A dot for each breakpoint and a band over the line the program stands on.
  fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
    let Some(marks) = cx.try_global::<DebugMarks>() else { return Vec::new() };
    let mut found: Vec<LineDecoration> = marks
      .breakpoints
      .lines(&self.0)
      .map(|line| line as usize)
      .filter(|line| rows.contains(line))
      .map(|line| LineDecoration::new(line).with_gutter_icon("icons/circle-dot.svg", cx.theme().danger))
      .collect();
    found.extend(
      marks
        .current
        .values()
        .filter(|(path, line)| *path == self.0 && rows.contains(&(*line as usize)))
        .map(|(_, line)| LineDecoration::new(*line as usize).with_background(cx.theme().warning.opacity(0.25))),
    );
    found
  }

  /// The column is reserved from the start, so the text does not move when the first breakpoint is set.
  fn has_gutter_icons(&self) -> bool {
    true
  }
}

/// Shows the marks in the editor of a file that can be debugged.
pub(crate) fn decorate(state: &mut EditorState, path: &Path, cx: &mut Context<EditorState>) {
  if Language::of(path).is_some() {
    // The collection lives as long as the editor, so its handle is not kept.
    state.create_line_decorations_collection(Rc::new(FileMarks(path.to_path_buf())), cx);
  }
}
