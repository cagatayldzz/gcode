//! Git change markers and review controls for the active editor buffer.

use super::*;
use crate::components::CenteredModal as _;
use crate::strings::{tr, trf};
use crate::{diff_view, theme::colors};
use gpui_kit::base::input::{GutterDecoration, GutterDecorationCollection, RopeExt as _};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::component::{h_flex, label::Label, Disableable as _};
use ws_git::conflict_markers::{conflict_regions, ConflictRegion};
use ws_git::editor_diff::{apply_editor_hunk, diff_stamp, editor_diff, DiffStamp, EditorChange, EditorDiff, HunkAction};

/// After this long the markers are read again even though nothing they are known to depend on changed, for changed ignore rules.
const REREAD_AFTER: Duration = Duration::from_secs(30);

/// The last read of the open buffer's Git state, kept so that an idle editor does not read the repository again.
#[derive(Clone)]
struct BufferRead {
  path: PathBuf,
  text: SharedString,
  line: u32,
  stamp: Option<DiffStamp>,
  at: std::time::Instant,
  diff: EditorDiff,
  conflicts: Vec<ConflictRegion>,
  blame: Option<ws_git::LineBlame>,
}

/// Keeps the selected editor change preview and its source comparison.
pub(super) struct GitPreview {
  shown: diff_view::ShownDiff,
  patch: String,
  staged: bool,
}

/// Owns the editor's Git change markers and callbacks for selected hunks.
pub(super) struct GitChanges {
  gutter: GutterDecorationCollection,
  diff: EditorDiff,
  /// Avoid reusing gutter decorations with the previous appearance's colors.
  gutter_colors: [Hsla; 3],
  /// The cursor line last attributed by the background Git watcher.
  blame: Option<(u32, ws_git::LineBlame)>,
  conflict_gutter: GutterDecorationCollection,
  conflicts: Vec<ConflictRegion>,
}

impl GitChanges {
  /// Attach the editor state needed to show Git markers and change actions.
  pub(super) fn new(state: &mut EditorState, cx: &mut Context<EditorState>) -> Self {
    Self {
      gutter: state.create_gutter_decorations_collection(Vec::new(), cx),
      diff: EditorDiff::default(),
      gutter_colors: gutter_colors(cx),
      blame: None,
      conflict_gutter: state.create_gutter_decorations_collection(Vec::new(), cx),
      conflicts: Vec::new(),
    }
  }

  /// Marks the lines between the conflict markers, so the conflicts of a file left by a merge can be told apart.
  pub(super) fn update_conflicts(&mut self, conflicts: Vec<ConflictRegion>, state: &Entity<EditorState>, cx: &mut App) {
    if self.conflicts == conflicts {
      return;
    }
    let text = state.read(cx).text();
    let offset = |line| if line < text.lines_len() { text.line_start_offset(line) } else { text.len() };
    let color = colors(cx).conflicted;
    self.conflict_gutter.set(
      conflicts.iter().map(|region| GutterDecoration::new(offset(region.lines.start)..offset(region.lines.end)).with_color(color)).collect(),
      cx,
    );
    self.conflicts = conflicts;
  }

  /// Forget attribution immediately when the buffer changes, until the watcher attributes the new text.
  pub(super) fn clear_blame(&mut self) {
    self.blame = None;
  }

  /// Refresh the recorded Git comparison used by gutter controls.
  pub(super) fn update(&mut self, diff: EditorDiff, state: &Entity<EditorState>, cx: &mut App) {
    let gutter_colors = gutter_colors(cx);
    if self.diff == diff && self.gutter_colors == gutter_colors {
      return;
    }
    let text = state.read(cx).text();
    let offset = |line| if line < text.lines_len() { text.line_start_offset(line) } else { text.len() };
    let marks: Vec<_> = diff.changes.iter().map(|change| (offset(change.lines.start)..offset(change.lines.end), change_color(change, cx))).collect();
    self.gutter.set(marks.iter().map(|(range, color)| GutterDecoration::new(range.clone()).with_color(*color)).collect(), cx);
    self.diff = diff;
    self.gutter_colors = gutter_colors;
  }
}

/// Read all three editor gutter marker colors in their addition, modification and deletion order.
fn gutter_colors(cx: &App) -> [Hsla; 3] {
  let palette = colors(cx);
  [palette.gutter_added, palette.gutter_modified, palette.gutter_deleted]
}

/// Select a gutter marker color for the change kind.
pub(crate) fn change_color(change: &EditorChange, cx: &App) -> Hsla {
  let [added, modified, deleted] = gutter_colors(cx);
  if change.lines.is_empty() {
    deleted
  } else if change.removed {
    modified
  } else {
    added
  }
}

impl EditorPanel {
  /// Refresh editor Git markers from the current buffer and repository state.
  pub(super) fn watch_git_changes(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      // Markers and attribution are only worked out again when the buffer, the cursor line or the repository changed.
      let mut last: Option<BufferRead> = None;
      loop {
        cx.background_executor().timer(Duration::from_millis(700)).await;
        let Ok(snapshot) = this.read_with(cx, |this, cx| {
          let path = this.active_file()?;
          let file = this.files.get(path)?;
          let state = file.state.read(cx);
          (state.text().len() as u64 <= MAX_FILE_BYTES)
            .then(|| (path.to_owned(), file.state.entity_id(), state.value(), state.cursor_position().line))
        }) else {
          break;
        };
        let Some((path, id, text, line)) = snapshot else { continue };
        let (target, buffer, previous) = (path.clone(), text.clone(), last.take());
        let now = cx.background_executor().now();
        let read = cx
          .background_executor()
          .spawn(async move {
            let stamp = diff_stamp(&target);
            match previous {
              Some(read)
                if read.path == target
                  && read.line == line
                  && read.stamp == stamp
                  && read.text == buffer
                  && now.saturating_duration_since(read.at) < REREAD_AFTER =>
              {
                read
              }
              _ => BufferRead {
                diff: editor_diff(&target, &buffer).unwrap_or_default(),
                conflicts: conflict_regions(&buffer),
                blame: ws_git::blame_line(&target, line as usize + 1, buffer.as_bytes()),
                path: target,
                text: buffer,
                line,
                stamp,
                at: now,
              },
            }
          })
          .await;
        // The result is applied on every round, also a kept one: an edit clears the attribution even when it is undone at once.
        let (diff, conflicts) = (read.diff.clone(), read.conflicts.clone());
        let blame = read.blame.clone().map(|item| (line, item));
        last = Some(read);
        if this
          .update(cx, |this, cx| {
            let Some(file) = this.files.get_mut(&path) else { return };
            if file.state.entity_id() != id || file.state.read(cx).value() != text {
              return;
            }
            // Check the position again because the cursor may move while Git is running.
            if file.state.read(cx).cursor_position().line == line && file.git.blame != blame {
              file.git.blame = blame;
              cx.notify();
            }
            if file.git.conflicts != conflicts {
              file.git.update_conflicts(conflicts, &file.state, cx);
              cx.notify();
            }
            if file.git.diff != diff {
              file.git.update(diff, &file.state, cx);
              file.minimap.update(cx, |map, cx| map.set_git_changes(&file.git.diff.changes, cx));
              cx.notify();
            }
          })
          .is_err()
        {
          break;
        }
      }
    })
  }

  /// The note written after the cursor's line, unless the profile turned it off.
  pub(super) fn inline_blame_annotation(&self, path: &Path, cx: &App) -> Option<impl IntoElement> {
    // Inline blame is an experiment: it is drawn only where the user turned it on.
    if !self.tab_preferences.as_ref().is_some_and(|store| store.0.read(cx).preferences.experiment_enabled(ws_storage::Experiment::InlineBlame)) {
      return None;
    }
    let file = self.files.get(path)?;
    let (row, blame) = file.git.blame.as_ref()?;
    if *row != file.state.read(cx).cursor_position().line {
      return None;
    }
    let when = crate::labels::time_ago(std::time::UNIX_EPOCH + Duration::from_secs(blame.time.max(0) as u64));
    let note = format!("{}, {when} · {}", blame.author, blame.summary);
    Some(crate::inline_blame::annotation(file.state.clone(), *row, note.into()))
  }

  /// Show conflict navigation and staged review when the open file has either.
  pub(super) fn review_controls(&self, path: &Path, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let file = self.files.get(path)?;
    let git = &file.git.diff;
    let conflicts = file.git.conflicts.len();
    if conflicts == 0 && git.staged.is_empty() {
      return None;
    }
    let mut controls = h_flex().gap_1().flex_none();
    if conflicts > 0 {
      let color = colors(cx).conflicted;
      controls = controls.child(
        Label::new(trf("gitChangesConflictsConflict", &[&conflicts, &(if conflicts == 1 { "" } else { "s" })]))
          .text_color(color)
          .font_weight(FontWeight::SEMIBOLD),
      );
      for (id, label, icon, forward) in [
        ("previous-editor-conflict", tr("gitChangesPreviousConflict"), IconName::ChevronUp, false),
        ("next-editor-conflict", tr("gitChangesNextConflict"), IconName::ChevronDown, true),
      ] {
        let path = path.to_owned();
        controls = controls.child(
          Button::new(id)
            .ghost()
            .xsmall()
            .icon(Icon::new(icon))
            .tooltip(label)
            .accessibility_label(label)
            .on_click(cx.listener(move |this, _, window, cx| this.jump_conflict(&path, forward, window, cx))),
        );
      }
    }
    if !git.staged.is_empty() {
      let path = path.to_owned();
      controls = controls.child(Button::new("staged-editor-diff").ghost().xsmall().label(tr("gitChangesStaged")).on_click(cx.listener(
        move |this, _, window, cx| {
          this.open_buffer_diff(&path, true, window, cx);
        },
      )));
    }
    Some(controls)
  }

  /// Open the preview for the change marker selected in the gutter.
  pub(super) fn open_gutter_change(&mut self, path: &Path, point: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.files.get(path) else { return };
    let state = file.state.read(cx);
    let bounds = state.input_bounds();
    if point.x < bounds.left() || point.x >= bounds.left() + window.rem_size() / 4. || !bounds.contains(&point) {
      return;
    }
    let Some(height) = state.line_height() else { return };
    if height <= Pixels::ZERO {
      return;
    }
    let row = (f32::from(point.y - bounds.top() - state.scroll_offset().y) / f32::from(height)).max(0.) as usize;
    let line = state.display_map().display_row_to_buffer_line(row);
    if !file.git.diff.changes.iter().any(|change| change.lines.contains(&line) || (change.lines.is_empty() && change.lines.start.abs_diff(line) <= 1))
    {
      return;
    }
    let staged = file.git.diff.unstaged.is_empty();
    self.reveal_position(path, line, 0, window, cx);
    self.open_buffer_diff(path, staged, window, cx);
  }

  /// Moves the cursor to the first conflict marker of a file, if it has one. Reads the buffer itself, since a file that was
  /// just opened has not been scanned yet.
  pub fn reveal_first_conflict(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.files.get(path) else { return };
    let text = file.state.read(cx).value().to_string();
    if let Some(region) = conflict_regions(&text).first() {
      self.reveal_position(path, region.lines.start, 0, window, cx);
    }
  }

  /// Move the editor selection to the next or previous conflict block.
  fn jump_conflict(&mut self, path: &Path, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.files.get(path) else { return };
    let line = file.state.read(cx).cursor_position().line as usize;
    let starts = || file.git.conflicts.iter().map(|region| region.lines.start);
    let target = if forward {
      starts().find(|start| *start > line).or_else(|| starts().next())
    } else {
      starts().rfind(|start| *start < line).or_else(|| starts().next_back())
    };
    if let Some(target) = target {
      self.reveal_position(path, target, 0, window, cx);
    }
  }

  /// Open a comparison based on the current editor contents.
  fn open_buffer_diff(&mut self, path: &Path, staged: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.files.get_mut(path) else { return };
    let patch = if staged { &file.git.diff.staged } else { &file.git.diff.unstaged };
    if patch.is_empty() {
      return;
    }
    let files = match diff_view::parse_patch(patch) {
      Ok(files) => files,
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    };
    let position = file.state.read(cx).cursor_position().line as usize + 1;
    let mut target = None;
    let mut distance = usize::MAX;
    diff_view::visit_patch_lines(patch, &files, |file, side, line, changed, _| {
      let next = line.abs_diff(position);
      if side == DiffSide::Modified && changed && next < distance {
        target = Some(DiffLinePosition::new(file.path().clone(), side, line));
        distance = next;
      }
    });
    let shown = diff_view::ShownDiff::new(files, patch, cx);
    if let Some(position) = target {
      shown.state().update(cx, |state, cx| state.scroll_to_line(position, cx));
    }
    file.git_preview = Some(GitPreview { shown, patch: patch.clone(), staged });
    cx.notify();
  }

  /// Display the current change block and its available actions.
  pub(super) fn render_git_preview(&self, path: &Path, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let file = self.files.get(path)?;
    let preview = file.git_preview.as_ref()?;
    let pending = self.git_operation.is_some();
    let actions: &[(&str, &str, HunkAction)] = if preview.staged {
      &[("unstage-editor-hunk", tr("gitChangesUnstageBlock"), HunkAction::Unstage)]
    } else {
      &[("stage-editor-hunk", tr("gitChangesStageBlock"), HunkAction::Stage), ("revert-editor-hunk", tr("gitChangesRevertBlock"), HunkAction::Revert)]
    };
    let close = path.to_owned();
    let mut bar = h_flex()
      .gap_2()
      .px_2()
      .py_1()
      .child(if preview.staged { tr("gitChangesStagedChanges") } else { tr("gitChangesUnstagedChanges") })
      .child(div().flex_1());
    for &(id, label, action) in actions {
      let path = path.to_owned();
      bar = bar.child(
        Button::new(id)
          .ghost()
          .xsmall()
          .label(label)
          .disabled(pending || (!preview.staged && file.dirty))
          .tooltip(if !preview.staged && file.dirty { tr("gitChangesSaveFile") } else { tr("gitChangesSelectLine") })
          .on_click(cx.listener(move |this, _, window, cx| this.request_hunk_action(&path, action, window, cx))),
      );
    }
    bar = bar.child(
      Button::new("close-editor-diff").ghost().xsmall().icon(Icon::new(IconName::Close)).accessibility_label(tr("gitChangesCloseChanges")).on_click(
        cx.listener(move |this, _, _, cx| {
          if let Some(file) = this.files.get_mut(&close) {
            file.git_preview = None;
          }
          cx.notify();
        }),
      ),
    );
    Some(v_flex().flex_none().h_56().min_h_0().border_b_1().border_color(cx.theme().border).child(bar).child(div().flex_1().min_h_0().child(
      if preview.shown.is_ready() {
        preview.shown.with_controls(preview.shown.view(cx).size_full(), cx).into_any_element()
      } else {
        crate::components::skeleton_lines(16)
      },
    )))
  }

  /// Capture the selected block before requesting a Git change to it.
  fn request_hunk_action(&mut self, path: &Path, action: HunkAction, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.files.get(path) else { return };
    if self.git_operation.is_some() || (file.dirty && !matches!(action, HunkAction::Unstage)) {
      return;
    }
    let Some(preview) = &file.git_preview else { return };
    let Some(selection) = preview.shown.state().read(cx).selected_lines().filter(|range| range.side() == range.end_side()) else {
      window.push_notification(crate::failure(tr("gitChangesSelectLineChanged")), cx);
      return;
    };
    let path = path.to_owned();
    let patch = preview.patch.clone();
    let lines = selection.start()..selection.end().saturating_add(1);
    let original = selection.side() == DiffSide::Original;
    if matches!(action, HunkAction::Revert) {
      let editor = cx.entity().downgrade();
      window.open_alert_dialog(cx, move |alert, _, _| {
        let (editor, path, patch, lines) = (editor.clone(), path.clone(), patch.clone(), lines.clone());
        alert
          .centered_modal()
          .title(tr("gitChangesRevertBlock3"))
          .description(tr("gitChangesRemovesSelected"))
          .confirm()
          .ok_text(tr("gitChangesRevertBlock2"))
          .ok_variant(ButtonVariant::Danger)
          .on_ok(move |_, window, cx| {
            let _ = editor.update(cx, |this, cx| this.run_hunk_action(path.clone(), patch.clone(), lines.clone(), original, action, window, cx));
            true
          })
      });
    } else {
      self.run_hunk_action(path, patch, lines, original, action, window, cx);
    }
  }

  /// Apply the selected action using the current buffer comparison.
  fn run_hunk_action(
    &mut self,
    path: PathBuf,
    patch: String,
    lines: Range<usize>,
    original: bool,
    action: HunkAction,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.git_operation.is_some() || self.files.get(&path).is_some_and(|file| file.dirty && !matches!(action, HunkAction::Unstage)) {
      return;
    }
    let target = path.clone();
    let work = cx
      .background_executor()
      .spawn(async move { apply_editor_hunk(&target, &patch, lines, original, action).map_err(|error| error.message().to_owned()) });
    self.git_operation = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.git_operation = None;
        match result {
          Ok(()) => {
            if let Some(file) = this.files.get_mut(&path) {
              file.git_preview = None;
            }
          }
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }
}
