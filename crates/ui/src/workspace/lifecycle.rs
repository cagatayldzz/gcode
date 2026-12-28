//! The life of the open project in the window: what is kept when it is left, and what is restored when it is shown again.

use super::*;
use crate::strings::tr;

/// What the window shows for a project that is not open at the moment.
#[derive(Default)]
pub(super) struct ProjectView {
  /// The page of the left panel (files, search, Git, extensions) this project was left on.
  pub(super) sidebar_tab: SidebarTab,
  /// The extension view shown when `sidebar_tab` is an extension's page.
  pub(super) contributed_tab: Option<String>,
  /// The page of the Git panel this project was left on.
  pub(super) git_view: GitView,
  pub(super) terminal_open: bool,
  pub(super) terminal_place: TerminalPlace,
  pub(super) split_open: bool,
  pub(super) expanded: HashSet<PathBuf>,
  pub(super) selected_entry: Option<PathBuf>,
  pub(super) selected_change: Option<PathBuf>,
  /// The text typed in the Changes filter: it filters this project's files only.
  pub(super) changes_filter: String,
  /// What the Git status said when the project was left: shown at once when it is opened again, until the status is read anew.
  pub(super) git: Option<Summary>,
}

impl Workspace {
  /// Changes the open project. Everything the window shows belongs to one project: the folder tree, the Git
  /// summary, the file or diff in the editor and the terminals. What the project being left shows is put away
  /// and comes back when it is opened again; its shells keep running.
  pub(super) fn switch_project(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut ProjectList)) {
    self.hovered_folder = None;
    self.settling = None;
    self.leave_settings();
    let before = self.projects.active.clone();
    if let Some(root) = &before {
      self.leave_project(root, cx);
    }
    self.close_project_search(cx);
    change(&mut self.projects);
    // A project that was opened stays in the navigator.
    self.projects.list_active();
    // Commit messages and pull request listings belong to the project that requested them.
    if self.projects.active != before {
      self.commit_generation = None;
      self.pr_task = None;
      self.pull_requests = PullRequests::Idle;
    }
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      crate::failures::save_failed(tr("commonTheProjectList"), error, cx);
    }
    if let Some(active) = self.projects.active.clone() {
      crate::recent::record_project(&self.profile.id, &active, cx);
    }
    self.all_changes_open = false;
    self.all_changes.update(cx, |view, cx| view.reset(cx));
    self.excluded.clear();
    self.history.clear();
    self.recent_authors.clear();
    self.branches.clear();
    self.history_stamp = None;
    self.rebuild_history(cx);
    self.compare = None;
    self.compare_open = false;
    self.compare_choices = None;
    self.compare_choices_task = None;
    self.history_limit = HISTORY_PAGE;
    self.selected_commit = None;
    self.commit_files.clear();
    self.enter_project(before, window, cx);
  }

  /// Keep what the window shows for `root`, the project being left.
  fn leave_project(&mut self, root: &Path, cx: &mut Context<Self>) {
    let view = ProjectView {
      sidebar_tab: self.sidebar_tab,
      contributed_tab: self.contributed_tab.clone(),
      git_view: self.git_view,
      terminal_open: self.terminal_open,
      terminal_place: self.terminal_place,
      split_open: self.split_open,
      expanded: std::mem::take(&mut self.expanded),
      selected_entry: self.selected_entry.take(),
      selected_change: self.selected_change.take(),
      changes_filter: self.changes_filter.read(cx).value().to_string(),
      git: self.git.clone(),
    };
    self.explorer_selection.clear();
    self.selection_anchor = None;
    // What the row of the project being left shows comes from here on from what is remembered, which can be ten seconds old: remember
    // what the window knows now, so a push that just ended is not shown as waiting.
    let status = self.git.as_ref().map(|git| {
      let (changed, push) = git.status();
      ProjectStatus { changed, push }
    });
    job_scope::remember_status(&mut self.project_status, root, status);
    // The commit message typed for it stays with it.
    let (summary, description) = self.commit_parts(cx);
    let draft = Draft { summary, description };
    self.retained.leave(root, view, draft);
  }

  /// Show the project that is active now, restoring what it showed when it was left.
  fn enter_project(&mut self, before: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    let after = self.projects.active.clone();
    // A project opened for the first time docks its terminals where they were last shown.
    let terminal_dock = self.settings.read(cx).preferences.terminal_dock;
    let (view, draft) = after.as_ref().map(|root| self.retained.enter(root)).unwrap_or_default();
    let view = view.unwrap_or_else(|| ProjectView { terminal_place: terminal_dock, ..ProjectView::default() });
    // The left panel belongs to the project: it opens on the page (files, Git, search, an extension) and the Git view that this
    // project was left on, and a project opened for the first time starts on the files.
    self.sidebar_tab = view.sidebar_tab;
    self.contributed_tab = view.contributed_tab;
    self.git_view = view.git_view;
    self.system_terminal = false;
    self.terminal_open = view.terminal_open;
    self.terminal_place = view.terminal_place;
    self.split_open = view.split_open;
    self.split_focused = false;
    self.expanded = view.expanded;
    let git_known = view.git;
    self.selected_entry = view.selected_entry;
    self.selected_change = view.selected_change;
    // The filter text belongs to the project it was typed for; a project opened for the first time starts with none.
    self.changes_filter.update(cx, |input, cx| input.set_value(view.changes_filter, window, cx));
    self.compare_filter.update(cx, |input, cx| input.set_value("", window, cx));
    self.set_commit_message(&draft.summary, &draft.description, window, cx);
    self.line_counts.clear();
    self.line_counts_read = None;
    if let (Some(root), Some(file)) = (after.clone(), self.selected_change.clone()) {
      self.change_view.update(cx, |view, cx| view.show(root, file, None, cx));
    }
    self.file_actions.clear_side();
    let preferences =
      after.as_ref().and_then(|root| self.projects.projects.iter().find(|project| &project.path == root)).map(|project| project.editor);
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| {
        if let (Some(root), Some(preferences)) = (&after, preferences) {
          editor.set_editor_preferences(root.clone(), preferences, cx);
        }
        editor.switch_project(before.clone(), after.clone(), cx);
      });
    }
    self.apply_language_approval(window, cx);
    self.reload_project_config(window, cx);
    // What the added folders of the project being left said does not belong to this one.
    self.folder_states.clear();
    // The Git status of a big repository takes long to read: the project opens with what it showed last time (or nothing) and the status
    // follows from the background, so that switching projects does not wait for it.
    self.set_git_summary(git_known, cx);
    // The views of the extensions (issues, notes) switch to the project at once, with what they showed for it before, instead of
    // showing the old project's list until the Git status has been read.
    self.sync_contributed(cx);
    // A clone has not produced a stable repository yet; defer indexing and file watchers until it finishes.
    if after.as_ref().is_some_and(|root| self.clone_work.as_ref().is_some_and(|work| &work.root == root)) {
      self.rows.clear();
      cx.notify();
      return;
    }
    self.rows = after.as_ref().map(|root| explorer::window_rows(root, self.added_folders(), &self.expanded)).unwrap_or_default();
    self.refresh_with_explorer_reveal(None, cx);
    if self.git_view != GitView::Changes {
      self.load_history(cx);
    }
    // A project left on the Branch view comes back with its branches listed.
    self.show_compare_list_when_needed(cx);
    self.ensure_shown_terminal(window, cx);
    self.warm_index(cx);
    if self.sidebar_tab == SidebarTab::Search {
      self.ensure_project_search(window, cx);
    }
    if self.terminal_open {
      self.focus_terminal(window, cx);
    } else if self.sidebar_tab == SidebarTab::Search {
      self.search_state.read(cx).focus_handle(cx).focus(window, cx);
    }
    cx.notify();
  }
}
