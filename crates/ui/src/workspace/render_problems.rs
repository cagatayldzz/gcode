//! The Problems panel: the errors and warnings the language server found in the project's files.

use super::*;
use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use gpui_kit::component::clipboard::Clipboard;
use ws_language::Severity;

impl Workspace {
  /// Shows or hides the list of problems the language servers report.
  pub(super) fn toggle_problems(&mut self, _: &crate::ToggleProblems, _: &mut Window, cx: &mut Context<Self>) {
    self.problems_open = !self.problems_open;
    cx.notify();
  }

  /// Opens the file of a problem with the cursor on it.
  fn open_problem(&mut self, path: PathBuf, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
    self.open_file(path.clone(), window, cx);
    self.editor_for_path(&path, cx).update(cx, |editor, cx| editor.reveal_position(&path, line as usize, column as usize, window, cx));
  }

  /// Jump to the next diagnostic in the focused document.
  pub(super) fn next_problem(&mut self, _: &crate::NextProblem, window: &mut Window, cx: &mut Context<Self>) {
    self.jump_problem(false, window, cx);
  }

  /// Jump to the previous diagnostic in the focused document.
  pub(super) fn previous_problem(&mut self, _: &crate::PreviousProblem, window: &mut Window, cx: &mut Context<Self>) {
    self.jump_problem(true, window, cx);
  }

  /// Route diagnostic navigation through the focused group and explain an empty result.
  fn jump_problem(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
    if !self.focused_editor(window, cx).update(cx, |editor, cx| editor.next_diagnostic(backwards, window, cx)) {
      window.push_notification(Notification::info(tr("renderProblemsNoDiagnosticsInTheCurrentFile")), cx);
    }
  }

  /// The list of problems under the editor, opened from the status bar's counts. A row opens the file at the problem.
  pub(super) fn render_problems_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let root = self.projects.active.clone()?;
    let palette = colors(cx);
    let mut files: Vec<_> = self.editor_panels().flat_map(|panel| panel.read(cx).problems_under(&root)).collect();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let total: usize = files.iter().map(|file| file.problems.len()).sum();
    let mut list = v_flex().id("problems-list").size_full().pb_2().overflow_y_scrollbar();
    for file in files {
      let name = file.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
      let folder =
        file.path.parent().and_then(|parent| parent.strip_prefix(&root).ok()).map(|parent| parent.display().to_string()).unwrap_or_default();
      list = list.child(
        h_flex()
          .px_3()
          .pt_2()
          .pb_1()
          .gap_2()
          .items_center()
          .child(Label::new(name).font_weight(FontWeight::SEMIBOLD))
          .child(Label::new(folder).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          .child(Label::new(file.problems.len().to_string()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      );
      for problem in file.problems {
        let (icon, color) = match problem.severity {
          Severity::Error => ("icons/circle-x.svg", palette.deleted),
          _ => ("icons/triangle-alert.svg", palette.modified),
        };
        let origin = crate::editor::problem_origin(&problem);
        let id = SharedString::from(format!(
          "problem:{}:{}:{}:{}",
          file.path.display(),
          problem.line,
          problem.column,
          problem.code.as_deref().unwrap_or("")
        ));
        let path = file.path.clone();
        let (line, column) = (problem.line, problem.column);
        list = list.child(
          h_flex()
            .id(id.clone())
            .keyboard_row(cx)
            .aria_label(problem.message.clone())
            .px_6()
            .py_1()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .hover(|row| row.bg(palette.hover))
            .child(Icon::empty().path(icon).size_4().flex_none().text_color(color))
            .child(Label::new(problem.message.clone()).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(Label::new(origin).flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
            .child(
              Label::new(trf("renderProblemsLnCol", &[&(problem.line + 1), &(problem.column + 1)]))
                .flex_none()
                .text_size(FONT_SIZE_SM)
                .text_color(palette.text_secondary),
            )
            // Offer the full message even when the row truncates it.
            .child(
              div()
                .flex_none()
                .child(Clipboard::new(SharedString::from(format!("{id}-copy"))).value(problem.message).tooltip(tr("renderProblemsCopyDiagnostic"))),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_problem(path.clone(), line, column, window, cx))),
        );
      }
    }
    if total == 0 {
      list = list.child(div().px_3().pt_2().child(Label::new(tr("renderProblemsNoProblemsHaveBeenDetectedIn")).text_color(palette.text_secondary)));
    }
    Some(
      v_flex()
        .flex_none()
        .h_56()
        .w_full()
        .bg(crate::theme::surface(palette.background, cx))
        .border_t_1()
        .border_color(palette.border)
        .child(
          h_flex()
            .flex_none()
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .child(Label::new(tr("commonProblems")).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(total.to_string()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
            .child(div().flex_1())
            .child(Button::new("problems-close").ghost().xsmall().icon(Icon::new(IconName::Close)).tooltip(tr("commonClose")).on_click(cx.listener(
              |this, _, _, cx| {
                this.problems_open = false;
                cx.notify();
              },
            ))),
        )
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element(),
    )
  }
}
