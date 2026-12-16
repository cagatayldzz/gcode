//! The project list, project switching and refreshing.

use super::*;
use std::cell::Cell;

impl Workspace {
  /// Asks to trust the project, which is what approves its language servers and formatters: they run code from the project. When the
  /// project is trusted already, they start at once.
  pub(super) fn confirm_enable_language_servers(&mut self, _: &EnableProjectLanguageServers, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.active.clone() else {
      window.push_notification(crate::failure("Open a project before enabling language servers."), cx);
      return;
    };
    if self.project_trusted(&project, cx) {
      self.apply_language_approval(window, cx);
      window.push_notification(Notification::info("Language servers enabled for this project."), cx);
      return;
    }
    self.ask_to_trust(
      project,
      "run its code",
      |this, window, cx| {
        // Replace the permission prompt with confirmation once trust is saved.
        window.remove_notification::<EnableProjectLanguageServers>(cx);
        window.push_notification(Notification::info("Language servers enabled for this project."), cx);
        this.apply_language_approval(window, cx);
      },
      window,
      cx,
    );
  }

  /// Starts the language servers and formatters of the open project when it is trusted; in a project that is not, they stay off.
  pub(super) fn apply_language_approval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.active.clone() else { return };
    let Ok(root) = project.canonicalize() else { return };
    if !self.project_trusted(&project, cx) {
      return;
    }
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.enable_language_servers(project.clone(), root.clone(), window, cx));
    }
  }

  /// Says why ⌘-click found no definition: the project's language servers are not approved yet (with a button for it), or none was found.
  pub(super) fn explain_language_servers(&mut self, hint: &LanguageHint, window: &mut Window, cx: &mut Context<Self>) {
    let notification = match hint {
      LanguageHint::NotApproved => Notification::info(
        "Go to definition needs the project's language server, which runs code from the project. Approve it once for this project.",
      )
      .id::<EnableProjectLanguageServers>()
      .action(|_, _, _| {
        Button::new("enable-language-servers").primary().small().label("Enable").on_click(|_, window, cx| {
          window.dispatch_action(Box::new(EnableProjectLanguageServers), cx);
        })
      }),
      LanguageHint::NoServer => {
        Notification::info("No language server was found for this file. Settings → Language servers shows what each language needs.")
      }
    };
    window.push_notification(notification, cx);
  }

  /// Adds the repositories directly inside the projects folder that are not listed yet, and says how many.
  pub(crate) fn add_projects_from_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let folder = self.new_project_dir(cx);
    let found = ws_git::find_repositories(&folder);
    let added = self.projects.add_all(found.iter().cloned());
    let message = match (added, found.len()) {
      (_, 0) => format!("No Git repositories in {}.", folder.display()),
      (0, _) => "Every project in that folder is already listed.".to_string(),
      (1, _) => "Added 1 project.".to_string(),
      (count, _) => format!("Added {count} projects."),
    };
    if added > 0 {
      if let Err(error) = self.projects.save(&self.profile.projects_path()) {
        eprintln!("Could not save the project list: {error}");
      }
      // With no project open before, the first one just opened.
      if self.terminal_tabs.is_empty() {
        self.ensure_terminal(window, cx);
        self.refresh_after_change(cx);
      }
    }
    window.push_notification(Notification::info(message), cx);
    cx.notify();
  }

  /// Remembers where the window is, shortly after it stopped moving or resizing, so that it opens there next time.
  pub(super) fn remember_window(&mut self, window: &Window, cx: &mut Context<Self>) {
    let (bounds, mode) = match window.window_bounds() {
      WindowBounds::Windowed(bounds) => (bounds, WindowMode::Windowed),
      WindowBounds::Maximized(bounds) => (bounds, WindowMode::Maximized),
      WindowBounds::Fullscreen(bounds) => (bounds, WindowMode::Fullscreen),
    };
    let placement = WindowPlacement {
      x: f32::from(bounds.origin.x),
      y: f32::from(bounds.origin.y),
      width: f32::from(bounds.size.width),
      height: f32::from(bounds.size.height),
      mode,
    };
    self.placement.set(Some(placement));
    self.window_save = cx.spawn(async move |_, cx| {
      cx.background_executor().timer(WINDOW_SAVE_DELAY).await;
      cx.background_executor()
        .spawn(async move {
          if let Err(error) = placement.save(&WindowPlacement::default_path()) {
            eprintln!("Could not save the window size: {error}");
          }
        })
        .await;
    });
  }

  /// Writes the latest placement now, without the delay, for when the app quits.
  pub(super) fn save_placement_now(&mut self) {
    // A pending delayed write would only repeat this one.
    self.window_save = Task::ready(());
    save_placement(&self.placement);
  }

  /// Opens the dialog that creates, clones or imports a project.
  pub fn add_project(&mut self, _: &AddProject, window: &mut Window, cx: &mut Context<Self>) {
    let location = self.new_project_dir(cx);
    let accounts = self.settings.read(cx).accounts.clone();
    let setup = cx.new(|cx| ProjectSetup::new(location, accounts, window, cx));
    self._setup_subscription = Some(cx.subscribe_in(&setup, window, |this, _, event: &ProjectReady, window, cx| {
      window.close_all_dialogs(cx);
      let path = event.0.clone();
      // The new project gets a tab in the title bar and starts with the default view.
      this.switch_project(window, cx, move |projects| {
        projects.add(path.clone());
        projects.set_favorite(&path, true);
      });
    }));
    self._clone_subscription = Some(cx.subscribe_in(&setup, window, |this, _, event: &CloneRequested, window, cx| {
      this.start_clones(event.urls.clone(), event.parent.clone(), window, cx);
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().p_0().width(px(560.)).child(setup.clone()));
  }

  /// Accept one clone batch and give the first repository the existing progress view.
  fn start_clones(&mut self, urls: Vec<String>, parent: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.clone_work.is_some() {
      window.push_notification(crate::failure("Wait for the current clone to finish before starting another."), cx);
      return;
    }
    window.close_all_dialogs(cx);
    self.clone_next(urls.into_iter(), parent, true, window, cx);
  }

  /// Run the next clone with its own credentials and progress, keeping the remaining URLs in the task.
  fn clone_next(&mut self, mut urls: std::vec::IntoIter<String>, parent: PathBuf, first: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(url) = urls.next() else { return };
    let Some(name) = ws_git::repository_name(&url) else { return };
    let root = parent.join(&name);
    let progress = Arc::new(Mutex::new(String::from("Connecting…")));
    let fraction = Arc::new(AtomicU32::new(0));
    self.clone_work = Some(CloneWork { root: root.clone(), progress: progress.clone(), fraction: fraction.clone() });
    // Open the first pending project and add later ones without moving focus away from the user's work.
    if first || self.projects.active.is_none() {
      self.switch_project(window, cx, |projects| {
        projects.add(root.clone());
        projects.set_favorite(&root, true);
      });
      self.sidebar_tab = SidebarTab::Git;
      self.sidebar_visible = true;
    } else {
      self.projects.add_all([root.clone()]);
      self.projects.set_favorite(&root, true);
      self.persist_projects();
      cx.notify();
    }
    let accounts = self.settings.read(cx).accounts.clone();
    let clone_parent = parent.clone();
    let work = cx.background_executor().spawn(async move {
      let credentials = crate::connections::credentials_for_url(&accounts, &url);
      ws_git::clone_with_progress(&url, &clone_parent, credentials.as_ref(), |line| {
        *progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = line.to_string();
        if let Some(value) = progress_fraction(line) {
          fraction.store((value * 1000.) as u32, Ordering::Relaxed);
        }
      })
    });
    // Redraw while the background process updates the shared progress without blocking the interface.
    let ticker = cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(PROGRESS_INTERVAL).await;
      if !this
        .update(cx, |this, cx| {
          cx.notify();
          this.clone_work.is_some()
        })
        .unwrap_or(false)
      {
        break;
      }
    });
    self.clone_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      drop(ticker);
      let _ = this.update_in(cx, |this, window, cx| {
        this.clone_work = None;
        match result {
          Ok(_) => {
            // A periodic missing-folder check may have run before Git created the destination.
            this.missing_projects.remove(&root);
            if this.projects.active.as_ref() == Some(&root) {
              this.refresh_with_explorer_reveal(None, cx);
              this.ensure_terminal(window, cx);
              this.warm_index(cx);
            }
          }
          Err(message) => {
            // Remove only the pending list entry; never delete a directory Git may have left behind.
            if this.projects.active.as_ref() == Some(&root) {
              this.switch_project(window, cx, |projects| projects.remove(&root));
            } else {
              this.projects.remove(&root);
              this.persist_projects();
            }
            window.push_notification(crate::failure(format!("Could not clone {name}: {message}")), cx);
          }
        }
        cx.notify();
        // A failed clone should still allow the rest of the selected repositories to run.
        this.clone_next(urls, parent, false, window, cx);
      });
    }));
  }

  /// Writes the project list; a failure is logged, the window keeps working.
  pub(super) fn persist_projects(&self) {
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      eprintln!("Could not save the project list: {error}");
    }
  }

  /// Asks before taking a project out of the app: its shells stop, its folder stays on disk.
  pub(crate) fn confirm_remove_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter().find(|project| project.path == path) else { return };
    let (title, workspace) = (SharedString::from(format!("Remove {}?", project.name())), cx.entity());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, path) = (workspace.clone(), path.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description("The project leaves the list and its terminals stop. The folder and its files stay on disk.")
        .width(px(430.))
        .confirm()
        .ok_text("Remove")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.remove_project(&path, window, cx));
          true
        })
    });
  }

  /// Takes a project out of the list. If it is the open one, another project opens.
  pub(super) fn remove_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if self.project_settings.is_some() {
      self.hide_terminal(window, cx);
    }
    if self.projects.active.as_deref() == Some(path) {
      let removed = path.to_path_buf();
      self.switch_project(window, cx, move |projects| projects.remove(&removed));
    } else {
      self.projects.remove(path);
      self.persist_projects();
    }
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.clear_editor_preferences(path, cx));
    }
    self.close_project_sessions(path, cx);
    self.views.remove(path);
    // A removed project's environment profiles go with it, so a project added again later starts clean.
    let environments_path = ws_storage::Environments::default_path();
    let mut environments = ws_storage::Environments::load(&environments_path);
    environments.forget(&Self::trust_key(path));
    if let Err(error) = environments.save(&environments_path) {
      ws_activity::error("environment", || format!("Could not save the environments: {error}"));
    }
    crate::recent::forget_project(&self.profile.id, path, cx);
    cx.notify();
  }

  /// Opens a project, or a file inside one, that the Dock menu offered: the project that holds the file comes first.
  pub(crate) fn open_recent(&mut self, path: PathBuf, file: bool, window: &mut Window, cx: &mut Context<Self>) {
    let project = self
      .projects
      .projects
      .iter()
      .filter(|project| if file { path.starts_with(&project.path) } else { path == project.path })
      .max_by_key(|project| project.path.components().count())
      .map(|project| project.path.clone());
    let Some(project) = project else {
      window.push_notification(crate::failure(format!("{} is no longer in this profile.", path.display())), cx);
      crate::recent::forget_project(&self.profile.id, &path, cx);
      return;
    };
    self.select_project(project, window, cx);
    if file {
      self.open_file(path, window, cx);
    }
  }

  /// The activity bar's project settings button: the settings of the open project take the main area, or give it back.
  pub fn toggle_project_settings(&mut self, _: &ToggleProjectSettings, window: &mut Window, cx: &mut Context<Self>) {
    if self.project_settings.is_some() {
      self.hide_terminal(window, cx);
    } else if let Some(path) = self.projects.active.clone() {
      self.open_project_settings(&path, window, cx);
    }
  }

  /// Shows the settings of a project (name, icon, color, Git remote) in the main area.
  pub(crate) fn open_project_settings(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter().find(|project| project.path == path).cloned() else { return };
    // The project list dialog may be what asked.
    window.close_all_dialogs(cx);
    let hosted = self.hosted_repository(&project.path, cx);
    let settings = cx.new(|cx| ProjectSettings::new(&project, hosted, self.renamed_remotes.get(&project.path).cloned(), window, cx));
    // The workspace draws the settings view itself, so it draws again when the view changes.
    self._settings_view_observer = Some(cx.observe(&settings, |_, _, cx| cx.notify()));
    self._project_settings_subscription = Some(cx.subscribe_in(&settings, window, |this, _, event: &ProjectSettingsEvent, window, cx| {
      let chosen = match event {
        ProjectSettingsEvent::RemoveRequested(path) => {
          this.confirm_remove_project(path.clone(), window, cx);
          return;
        }
        ProjectSettingsEvent::SyncRenamed(path) => {
          this.sync_renamed_remote(path.clone(), window, cx);
          return;
        }
        ProjectSettingsEvent::EditorChanged(root, preferences) => {
          if let Some(project) = this.projects.projects.iter_mut().find(|project| &project.path == root) {
            project.editor = *preferences;
            for panel in this.editor_panels() {
              panel.update(cx, |editor, cx| editor.set_editor_preferences(root.clone(), *preferences, cx));
            }
            if let Err(error) = this.projects.save(&this.profile.projects_path()) {
              window.push_notification(crate::failure(format!("Could not save editor settings: {error}")), cx);
            }
          }
          return;
        }
        ProjectSettingsEvent::Save(chosen) => chosen.clone(),
      };
      if chosen.rename_repository {
        this.confirm_repository_rename(chosen, window, cx);
      } else {
        this.apply_project_settings(chosen, None, window, cx);
      }
    }));
    self.terminal_open = false;
    // Only one settings view shows at a time: the app's Settings give way, and their button stops looking chosen.
    self.app_settings = None;
    self.project_settings = Some(settings);
    self.check_remote_rename(cx);
    cx.notify();
  }

  /// Takes the project settings view off the main area (the caller decides what is shown instead and where the keyboard goes).
  pub(super) fn leave_project_settings(&mut self) {
    self.project_settings = None;
    self._project_settings_subscription = None;
    self._settings_view_observer = None;
    self.app_settings = None;
  }

  /// Renames a project's folder on disk and points the project at it. Returns the new path. Nothing changes when the
  /// name is not a plain folder name, the target exists, a file has unsaved changes, or the move fails.
  pub(super) fn rename_project_folder(&mut self, path: &Path, name: &str, cx: &mut Context<Self>) -> Result<PathBuf, String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
      return Err("the name cannot be used as a folder name".into());
    }
    let target = path.with_file_name(name);
    if target == path {
      return Ok(target);
    }
    if target.exists() {
      return Err(format!("{} already exists", display_path(&target)));
    }
    if self.editor_panels().any(|panel| panel.read(cx).has_unsaved_under(path)) || self.editor_saves.keys().any(|open| open.starts_with(path)) {
      return Err("save or discard the open files first".into());
    }
    std::fs::rename(path, &target).map_err(|error| error.to_string())?;
    let active = self.projects.active.as_deref() == Some(path);
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.close_project(path, active, cx));
    }
    self.projects.relocate(path, &target);
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.clear_editor_preferences(path, cx));
    }
    if let Some(project) = self.projects.projects.iter().find(|project| project.path == target) {
      for panel in self.editor_panels() {
        panel.update(cx, |editor, cx| editor.set_editor_preferences(target.clone(), project.editor, cx));
      }
    }
    Ok(target)
  }

  /// Switch the window to the selected project and restore its view state.
  pub(super) fn select_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&path) {
      self.switch_project(window, cx, move |projects| projects.active = Some(path));
    }
  }

  /// Changes the open project. Everything the window shows belongs to one project: the folder tree, the Git
  /// summary, the file or diff in the editor and the terminals. What the project being left shows is put away
  /// and comes back when it is opened again; its shells keep running.
  pub(super) fn switch_project(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut ProjectList)) {
    self.hovered_folder = None;
    self.settling = None;
    self.leave_project_settings();
    let before = self.projects.active.clone();
    if let Some(root) = &before {
      let view = ProjectView {
        sidebar_tab: self.sidebar_tab,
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
      self.views.insert(root.clone(), view);
      // What the tab of the project being left shows comes from here on from what is remembered, which can be ten seconds old: remember
      // what the window knows now, so a push that just ended is not shown as waiting.
      let status = self.git.as_ref().map(|git| {
        let (changed, push) = git.status();
        ProjectStatus { changed, push }
      });
      job_scope::remember_status(&mut self.project_status, root, status);
      // The commit message typed for it stays with it.
      let draft =
        Draft { summary: self.commit_summary.read(cx).value().to_string(), description: self.commit_description.read(cx).value().to_string() };
      self.drafts.put_away(root, draft);
    }
    self.close_project_search(cx);
    change(&mut self.projects);
    // Commit messages and pull request listings belong to the project that requested them.
    if self.projects.active != before {
      self.commit_generation = None;
      self.pr_task = None;
      self.pull_requests = PullRequests::Idle;
    }
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      eprintln!("Could not save the project list: {error}");
    }
    if let Some(active) = self.projects.active.clone() {
      crate::recent::record_project(&self.profile.id, &active, cx);
    }
    self.all_changes_open = false;
    self.all_changes.update(cx, |view, cx| view.reset(cx));
    self.excluded.clear();
    self.history.clear();
    self.compare = None;
    self.compare_open = false;
    self.compare_choices = None;
    self.compare_choices_task = None;
    self.history_limit = HISTORY_PAGE;
    self.selected_commit = None;
    let after = self.projects.active.clone();
    // A project opened for the first time docks its terminals where they were last shown.
    let terminal_dock = self.settings.read(cx).preferences.terminal_dock;
    let view = after
      .as_ref()
      .and_then(|root| self.views.remove(root))
      .unwrap_or_else(|| ProjectView { terminal_place: terminal_dock, ..ProjectView::default() });
    self.sidebar_tab = view.sidebar_tab;
    self.git_view = view.git_view;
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
    let draft = after.as_ref().map(|root| self.drafts.take(root)).unwrap_or_default();
    self.commit_summary.update(cx, |input, cx| input.set_value(draft.summary, window, cx));
    self.commit_description.update(cx, |input, cx| input.set_value(draft.description, window, cx));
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
    self.rows = after.as_ref().map(|root| explorer::rows(root, &self.expanded)).unwrap_or_default();
    self.refresh_with_explorer_reveal(None, cx);
    if self.git_view == GitView::History {
      self.load_history(cx);
    }
    self.ensure_terminal(window, cx);
    self.warm_index(cx);
    self.check_remote_rename(cx);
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

/// Writes the placement in `latest` (once) to `window.json`; a failure is logged.
pub(super) fn save_placement(latest: &Cell<Option<WindowPlacement>>) {
  if let Some(placement) = latest.take() {
    if let Err(error) = placement.save(&WindowPlacement::default_path()) {
      eprintln!("Could not save the window size: {error}");
    }
  }
}

// What the settings page shows and does about the servers of this window's editors.
impl Workspace {
  /// The running language servers of every editor group, each project folder and family once.
  pub(crate) fn running_language_servers(&self, cx: &App) -> Vec<ws_language::ServerKey> {
    let mut running: Vec<_> = self.editor_panels().flat_map(|panel| panel.read(cx).running_language_servers()).collect();
    running.sort();
    running.dedup();
    running
  }

  /// Restart the servers of every editor group, with a fresh restart allowance.
  pub(crate) fn restart_language_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.restart_language_servers(window, cx));
    }
  }
}
