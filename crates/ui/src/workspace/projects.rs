//! The project list, project switching and refreshing.

use super::*;
use crate::strings::{tr, trf};
use std::cell::Cell;

impl Workspace {
  /// Asks to trust the project, which is what approves its language servers and formatters: they run code from the project. When the
  /// project is trusted already, they start at once.
  pub(super) fn confirm_enable_language_servers(&mut self, _: &EnableProjectLanguageServers, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("projectsOpenProject")), cx);
      return;
    };
    if self.project_trusted(&project, cx) {
      self.apply_language_approval(window, cx);
      window.push_notification(Notification::info(tr("projectsLanguageServers")), cx);
      return;
    }
    let asked = project.clone();
    self.ask_to_trust(
      project,
      tr("commonRunItsCode"),
      move |this, window, cx| {
        if this.projects.active.as_ref() != Some(&asked) {
          return;
        }
        // Replace the permission prompt with confirmation once trust is saved.
        window.remove_notification::<EnableProjectLanguageServers>(cx);
        window.push_notification(Notification::info(tr("projectsLanguageServers")), cx);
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
      LanguageHint::NotApproved => Notification::info(tr("projectsGoDefinition")).id::<EnableProjectLanguageServers>().action(|_, _, _| {
        Button::new("enable-language-servers").primary().small().label(tr("commonEnable")).on_click(|_, window, cx| {
          window.dispatch_action(Box::new(EnableProjectLanguageServers), cx);
        })
      }),
      LanguageHint::NoServer => Notification::info(tr("projectsNoLanguage")),
    };
    window.push_notification(notification, cx);
  }

  /// Adds the repositories directly inside the projects folder that are not listed yet, and says how many.
  pub(crate) fn add_projects_from_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let folder = self.new_project_dir(cx);
    // Looking into every folder of it can take long, so it happens off the interface thread.
    let work = cx.background_executor().spawn({
      let folder = folder.clone();
      async move { ws_git::find_repositories(&folder) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let found = work.await;
      let _ = this.update_in(cx, |this, window, cx| this.add_found_projects(&folder, &found, window, cx));
    })
    .detach();
  }

  /// Lists the repositories found in the projects folder and says how many were new.
  fn add_found_projects(&mut self, folder: &Path, found: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
    let added = self.projects.add_all(found.iter().cloned());
    let message = match (added, found.len()) {
      (_, 0) => trf("projectsNoGit", &[&folder.display()]),
      (0, _) => tr("projectsEveryProject").to_string(),
      (1, _) => tr("projectsAdded1Project").to_string(),
      (count, _) => trf("projectsAddedCount", &[&count]),
    };
    if added > 0 {
      if let Err(error) = self.projects.save(&self.profile.projects_path()) {
        crate::failures::save_failed(tr("commonTheProjectList"), error, cx);
      }
      // With no project open before, the first one just opened.
      if self.terminal_tabs.is_empty() {
        self.ensure_shown_terminal(window, cx);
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
            ws_activity::error("window", || format!("Could not save the window size: {error}"));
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
    self.show_project_setup(None, window, cx);
  }

  /// Opens the dialog that adds a project, on `mode` when one was asked for.
  pub(super) fn show_project_setup(&mut self, mode: Option<crate::project_setup::SetupMode>, window: &mut Window, cx: &mut Context<Self>) {
    // Adding a project leaves the welcome screen, so the new project is what shows behind the dialog.
    self.welcome_open = false;
    cx.notify();
    let location = self.new_project_dir(cx);
    let accounts = self.settings.read(cx).accounts.clone();
    let setup = cx.new(|cx| ProjectSetup::new(location, accounts, window, cx));
    if let Some(mode) = mode {
      setup.update(cx, |setup, cx| setup.set_mode(mode, window, cx));
    }
    self._setup_subscription = Some(cx.subscribe_in(&setup, window, |this, _, event: &ProjectReady, window, cx| {
      window.close_all_dialogs(cx);
      let paths = event.0.clone();
      let Some(path) = paths.first().cloned() else { return };
      // Every new project gets a tab in the title bar; the first one is opened and starts with the default view.
      this.switch_project(window, cx, move |projects| {
        projects.add_all(paths.iter().cloned());
        for path in &paths {
          projects.set_favorite(path, true);
        }
        if let Some(first) = paths.first() {
          projects.add(first.clone());
        }
      });
      // Trust is asked for the project that opens, never one dialog on top of another; the others are asked about when
      // something first needs it.
      if !this.project_trusted(&path, cx) {
        this.ask_to_trust(path, tr("commonRunItsCode"), |_, _, _| {}, window, cx);
      }
    }));
    self._clone_subscription = Some(cx.subscribe_in(&setup, window, |this, _, event: &CloneRequested, window, cx| {
      this.start_clones(event.urls.clone(), event.parent.clone(), window, cx);
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().p_0().child(setup.clone()));
  }

  /// Accept one clone batch and give the first repository the existing progress view.
  fn start_clones(&mut self, urls: Vec<String>, parent: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.clone_work.is_some() {
      window.push_notification(crate::failure(tr("projectsWaitCurrent")), cx);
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
    let progress = Arc::new(Mutex::new(String::from(tr("commonConnecting"))));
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
      self.persist_projects(cx);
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
              this.ensure_shown_terminal(window, cx);
              this.warm_index(cx);
            }
          }
          Err(message) => {
            // Remove only the pending list entry; never delete a directory Git may have left behind.
            if this.projects.active.as_ref() == Some(&root) {
              this.switch_project(window, cx, |projects| projects.remove(&root));
            } else {
              this.projects.remove(&root);
              this.persist_projects(cx);
            }
            window.push_notification(crate::failure(trf("projectsCloneNameFailed", &[&name, &message])), cx);
          }
        }
        cx.notify();
        // A failed clone should still allow the rest of the selected repositories to run.
        this.clone_next(urls, parent, false, window, cx);
      });
    }));
  }

  /// Writes the project list; a failure is shown, the window keeps working.
  pub(super) fn persist_projects(&self, cx: &mut App) {
    if let Err(error) = self.projects.save(&self.profile.projects_path()) {
      crate::failures::save_failed(tr("commonTheProjectList"), error, cx);
    }
  }

  /// Asks before taking a project out of the app: its shells stop, its folder stays on disk.
  pub(crate) fn confirm_remove_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter().find(|project| project.path == path) else { return };
    let (title, workspace) = (SharedString::from(trf("commonRemoveQuestion", &[&project.name()])), cx.entity());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, path) = (workspace.clone(), path.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("projectsProjectLeaves"))
        .confirm()
        .ok_text(tr("commonRemove"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.remove_project(&path, window, cx));
          true
        })
    });
  }

  /// Shows the settings of a project in a dialog.
  pub(super) fn open_project_modal(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.projects.projects.iter().find(|project| project.path == path).cloned() else { return };
    let workspace = cx.weak_entity();
    let servers = self.listed_servers(&project.path, &project.path, cx);
    let categories = self.projects.categories.clone();
    let assistants =
      crate::assistants::enabled(&self.settings.read(cx).preferences.agents).into_iter().map(|assistant| (assistant.id, assistant.name)).collect();
    let choices = crate::project_modal::Choices { categories, assistants };
    let modal = cx.new(|cx| crate::project_modal::ProjectModal::new(project, servers, choices, workspace, window, cx));
    // The content has its own close button beside its heading.
    window.open_dialog(cx, move |dialog, _, _| {
      dialog.centered_modal().width(crate::components::PICKER_WIDTH).close_button(false).p_0().child(modal.clone())
    });
  }

  /// Keeps what was chosen in the project's settings dialog.
  pub(crate) fn save_project(&mut self, mut edited: Project, new_category: &str, cx: &mut Context<Self>) {
    if let Some(id) = self.projects.add_category(new_category) {
      edited.category = Some(id);
    }
    // Open files follow new indentation and line ending settings at once.
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.set_editor_preferences(edited.path.clone(), edited.editor, cx));
    }
    if let Some(project) = self.projects.projects.iter_mut().find(|project| project.path == edited.path) {
      project.name = edited.name;
      project.icon = edited.icon;
      project.color = edited.color;
      project.disabled_assistants = edited.disabled_assistants;
      project.category = edited.category;
      project.pinned = edited.pinned;
      project.editor = edited.editor;
    }
    self.persist_projects(cx);
    cx.notify();
  }

  /// Takes a project out of the list. If it is the open one, another project opens.
  pub(super) fn remove_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_deref() == Some(path) {
      let removed = path.to_path_buf();
      self.switch_project(window, cx, move |projects| projects.remove(&removed));
    } else {
      self.projects.remove(path);
      self.persist_projects(cx);
    }
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| {
        editor.release_project(path, cx);
        editor.clear_editor_preferences(path, cx);
      });
    }
    self.close_project_sessions(path, cx);
    self.retained.forget(path);
    // A removed project's environment profiles go with it, so a project added again later starts clean.
    let environments_path = ws_storage::Environments::default_path();
    let mut environments = ws_storage::Environments::load(&environments_path);
    environments.forget(&Self::trust_key(path));
    if let Err(error) = environments.save(&environments_path) {
      crate::failures::save_failed(tr("projectsEnvironments"), error, cx);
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
      window.push_notification(crate::failure(trf("projectsNoLonger", &[&path.display()])), cx);
      crate::recent::forget_project(&self.profile.id, &path, cx);
      return;
    };
    self.select_project(project, window, cx);
    if file {
      self.open_file(path, window, cx);
    }
  }

  /// Takes the app's Settings off the main area (the caller decides what is shown instead and where the keyboard goes).
  pub(super) fn leave_settings(&mut self) {
    self.app_settings = None;
    // The Automations page and the window of a new conversation give way the same way.
    self.automations_open = false;
    self.inbox_open = false;
    self.spotify_open = false;
    // The draft in that window is remembered, so that the Activity button can go on with it. A window with nothing written
    // clears the memory, since it was the last thing the user was on.
    if let Some(composer) = self.composer.take() {
      self.left_draft = composer.draft;
    }
    self.shown_chat = None;
  }

  /// Switches to the project chosen in the project menu without changing what the window shows: the page chosen in the rail (activity,
  /// code, Git, terminal, an extension), the conversation open in it and the window of a new conversation all stay. A new conversation
  /// that is being written follows the choice, keeping its text.
  pub(super) fn select_project_keeping_view(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    // `switch_project` shows the page the project was left on; what is shown now is put aside to be put back after it.
    let (sidebar_tab, contributed_tab, system_terminal) = (self.sidebar_tab, self.contributed_tab.clone(), self.system_terminal);
    let shown_chat = self.shown_chat.clone();
    let (automations_open, inbox_open, spotify_open) = (self.automations_open, self.inbox_open, self.spotify_open);
    let composer = self.composer.take();
    self.select_project(path.clone(), window, cx);
    self.sidebar_tab = sidebar_tab;
    self.contributed_tab = contributed_tab;
    self.system_terminal = system_terminal;
    self.automations_open = automations_open;
    self.inbox_open = inbox_open;
    self.spotify_open = spotify_open;
    self.shown_chat = shown_chat;
    if let Some(composer) = composer {
      self.composer = Some(composer);
      self.read_composer_branch(cx);
      // A written conversation moves to the chosen project.
      self.open_composer(path, window, cx);
    }
    cx.notify();
  }

  /// Switch the window to the selected project and restore its view state.
  pub(super) fn select_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&path) {
      self.switch_project(window, cx, move |projects| projects.active = Some(path));
    }
  }
}

/// Writes the placement in `latest` (once) to `window.json`; a failure is logged.
pub(super) fn save_placement(latest: &Cell<Option<WindowPlacement>>) {
  if let Some(placement) = latest.take() {
    if let Err(error) = placement.save(&WindowPlacement::default_path()) {
      ws_activity::error("window", || format!("Could not save the window size: {error}"));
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
