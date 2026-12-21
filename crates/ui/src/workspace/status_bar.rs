//! The status bar at the foot of the window, as a code editor has it: the branch and what it is ahead or behind by and the problems at the
//! left, and what concerns the file in front at the right.

use super::*;
use gpui_kit::component::status_bar::StatusBar;
use ws_language::Severity;

impl Workspace {
  /// The bar, or nothing where no code is on screen: in Zen mode, on the Activity page, in a conversation and in the full-width
  /// terminals.
  pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if self.zen || self.activity_open || self.shown_chat.is_some() || self.full_area_open() {
      return None;
    }
    let root = self.projects.active.clone()?;
    let palette = colors(cx);
    let item = |id: &'static str| Button::new(id).ghost().xsmall().cursor_pointer();
    let mut bar = StatusBar::new();
    if let Some(git) = &self.git {
      bar = bar.left(
        item("status-branch")
          .icon(Icon::empty().path("icons/git-branch.svg"))
          .label(git.branch.clone())
          .tooltip("Show changes")
          .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ShowChangesPane), cx)),
      );
      if let Some(sync) = git.sync.as_ref().filter(|sync| sync.upstream && sync.has_commits) {
        bar = bar.left(
          item("status-sync")
            .icon(Icon::empty().path("icons/refresh-cw.svg"))
            .label(format!("{}↓ {}↑", sync.behind, sync.ahead))
            .tooltip(format!("Synchronize with {}", sync.remote))
            .disabled(!self.remote_sync_ready())
            .on_click(cx.listener(|this, _, window, cx| this.sync_remote(window, cx))),
        );
      }
    }
    let (mut errors, mut warnings) = (0, 0);
    for file in self.editor_panels().flat_map(|panel| panel.read(cx).problems_under(&root)) {
      for problem in file.problems {
        match problem.severity {
          Severity::Error => errors += 1,
          Severity::Warning => warnings += 1,
          Severity::Info | Severity::Hint => {}
        }
      }
    }
    bar = bar.left(
      item("status-problems")
        .icon(IconName::TriangleAlert)
        .label(format!("{errors} errors, {warnings} warnings"))
        .tooltip("Show problems")
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ToggleProblems), cx)),
    );
    // The file of the group the user works in.
    let panel = match self.split_editor.as_ref().filter(|_| self.split_open && self.split_focused) {
      Some(split) => split,
      None => &self.editor_panel,
    };
    if let Some(file) = panel.read(cx).file_facts(cx) {
      bar = bar
        .right(
          item("status-position")
            .label(format!("Ln {}, Col {}", file.line, file.column))
            .tooltip("Go to line")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::GoToLine), cx)),
        )
        .right(format!("{}: {}", if file.hard_tabs { "Tab Size" } else { "Spaces" }, file.tab_size))
        .right("UTF-8")
        .right(if file.crlf { "CRLF" } else { "LF" })
        .right(file.language);
    }
    Some(div().flex_none().w_full().text_xs().border_t_1().border_color(palette.border).child(bar).into_any_element())
  }
}
