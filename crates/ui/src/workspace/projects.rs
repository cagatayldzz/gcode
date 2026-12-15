//! The project list, project switching and refreshing.

use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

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
      LanguageHint::NotApproved => Notification::info("Go to definition needs the project's language server, which runs code from the project. Approve it once for this project.")
        .id::<EnableProjectLanguageServers>()
        .action(|_, _, _| {
          Button::new("enable-language-servers").primary().small().label("Enable").on_click(|_, window, cx| {
            window.dispatch_action(Box::new(EnableProjectLanguageServers), cx);
          })
        }),
      LanguageHint::NoServer => Notification::info(
        "No TypeScript language server was found. Install typescript or typescript-language-server in the project, or typescript-language-server globally.",
      ),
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

  /// Asks for a name and adds a category at the top of the list. The projects below the name can be ticked: they are in the new
  /// category as soon as it exists, so it does not start empty.
  pub(crate) fn create_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // The ticks live outside the dialog, which is drawn again after each click.
    let ticked: Rc<RefCell<HashSet<PathBuf>>> = Rc::default();
    let choices: Vec<(PathBuf, SharedString, SharedString)> = self
      .projects
      .projects
      .iter()
      .map(|project| (project.path.clone(), SharedString::from(project.name()), SharedString::from(crate::components::display_path(&project.path))))
      .collect();
    let list =
      {
        let ticked = ticked.clone();
        move |_: &mut Window, cx: &mut App| -> Option<AnyElement> {
          if choices.is_empty() {
            return None;
          }
          let muted = cx.theme().muted_foreground;
          let rows: Vec<AnyElement> =
            choices
              .iter()
              .map(|(path, name, folder)| {
                let toggled = path.clone();
                let ticked = ticked.clone();
                let on = ticked.borrow().contains(path);
                h_flex()
                  .id(SharedString::from(format!("category-pick-{}", path.display())))
                  .gap_2()
                  .px_2()
                  .py_1()
                  .rounded_md()
                  .items_center()
                  .cursor_pointer()
                  .child(Checkbox::new(SharedString::from(format!("category-pick-check-{}", path.display()))).checked(on))
                  .child(v_flex().flex_1().min_w_0().child(Label::new(name.clone()).overflow_hidden().whitespace_nowrap().text_ellipsis()).child(
                    Label::new(folder.clone()).text_size(FONT_SIZE_SM).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis(),
                  ))
                  .on_click(move |_, window, _| {
                    // Ticking again takes the project out of the choice.
                    let mut ticked = ticked.borrow_mut();
                    if !ticked.remove(&toggled) {
                      ticked.insert(toggled.clone());
                    }
                    drop(ticked);
                    window.refresh();
                  })
                  .into_any_element()
              })
              .collect();
          Some(
            v_flex()
              .gap_1()
              .child(Label::new("Add projects to it").text_size(FONT_SIZE_SM).text_color(muted))
              .child(v_flex().max_h_64().children(rows).overflow_y_scrollbar())
              .into_any_element(),
          )
        }
      };
    self.ask_name_with("New category", "Category name", "Press Enter to add the category.", "", list, window, cx, move |this, name, _, cx| {
      if name.trim().is_empty() {
        return Err("Enter a name for the category.".into());
      }
      let id = this.projects.add_category(name);
      // The list order is kept: the ticked projects join the category where they are.
      let chosen: Vec<PathBuf> =
        this.projects.projects.iter().filter(|project| ticked.borrow().contains(&project.path)).map(|p| p.path.clone()).collect();
      for path in chosen {
        this.projects.set_category(&path, Some(&id));
      }
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Puts a project in the place and the category of another one: dragging a row in the project list in Settings.
  pub(crate) fn move_project_before(&mut self, dragged: &Path, target: &Path, cx: &mut Context<Self>) {
    if self.projects.move_project_before(dragged, target) {
      self.persist_projects();
      cx.notify();
    }
  }

  /// Swaps two projects in the project bar while one is dragged over the other.
  /// Swaps two project tabs, and has every tab that moved slide from where it was to its new place.
  pub(crate) fn swap_projects(&mut self, first: &Path, second: &Path, gap: Pixels, cx: &mut Context<Self>) {
    let favorites = |this: &Self| this.projects.favorites().map(|project| project.path.clone()).collect::<Vec<_>>();
    if self.tab_swapped_at.is_some_and(|at| at.elapsed() < render_projects::TAB_SLIDE) {
      return;
    }
    let before = favorites(self);
    if self.projects.swap_projects(first, second) {
      self.tab_swapped_at = Some(Instant::now());
      let after = favorites(self);
      let bounds = self.tab_bounds.borrow();
      if let Some(origin) = before.first().and_then(|path| bounds.get(path)).map(|bounds| bounds.left()) {
        // Lay the new order out from the same starting point, one tab after the other.
        let mut left = origin;
        let mut arrived = HashMap::new();
        for path in &after {
          let Some(tab) = bounds.get(path) else { break };
          arrived.insert(path.clone(), left);
          left += tab.size.width + gap;
        }
        self.tab_swaps += 1;
        for (path, to) in arrived {
          if let Some(from) = bounds.get(&path).map(|bounds| bounds.left()) {
            let shift = f32::from(from - to);
            if shift.abs() > 0.5 {
              self.tab_slides.insert(path, (shift, self.tab_swaps));
            }
          }
        }
      }
      drop(bounds);
      self.persist_projects();
      cx.notify();
    }
  }

  /// Toggle the project star and close its running sessions when it leaves favorites. An open project that leaves favorites hands the
  /// window to the first remaining favorite, or to no project when none is left, so no tab stays in the title bar for an unstarred project.
  pub(crate) fn toggle_favorite(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let favorite = self.projects.projects.iter().find(|project| project.path == path).is_some_and(|project| project.favorite);
    self.projects.set_favorite(path, !favorite);
    if favorite {
      self.close_project_sessions(path, cx);
      if self.projects.active.as_deref() == Some(path) && self.terminal_open {
        self.hide_terminal(window, cx);
      }
      // The title bar lists favorites only; the project being unstarred must not stay behind as a lead tab.
      if self.projects.active.as_deref() == Some(path) {
        let next = self.projects.favorites().next().map(|project| project.path.clone());
        match next {
          Some(next) => self.select_project(next, window, cx),
          // With no favorite left, no project stays open; the window shows that no project is selected.
          None => self.switch_project(window, cx, |projects| projects.active = None),
        }
      }
    }
    self.persist_projects();
    cx.notify();
  }

  /// Release the project's shells and script jobs, and clear saved session visibility.
  fn close_project_sessions(&mut self, path: &Path, cx: &mut Context<Self>) {
    self.clear_project_scripts(path, cx);
    self.terminal_tabs.remove(path);
    if let Some(view) = self.views.get_mut(path) {
      view.terminal_open = false;
    }
  }

  /// Stars a branch of the open project, or takes its star away: starred branches are listed first in the branch menu.
  pub(crate) fn toggle_favorite_branch(&mut self, branch: &str, cx: &mut Context<Self>) {
    let Some(path) = self.projects.active.clone() else { return };
    let favorite = self.projects.favorite_branches(&path).iter().any(|name| name == branch);
    self.projects.set_favorite_branch(&path, branch, !favorite);
    self.persist_projects();
    cx.notify();
  }

  /// Makes a category from a project, unnamed: the menu's way to start one without a second project.
  pub(crate) fn new_category(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_name("New category", "Category name", "Press Enter to add the category.", "", window, cx, move |this, name, _, cx| {
      let id = this.projects.add_category(name);
      this.projects.set_category(&project, Some(&id));
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Renames a category. An empty name makes it unnamed again.
  pub(crate) fn rename_category(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let initial = self.projects.categories.iter().find(|category| category.id == id).map(|category| category.name.clone()).unwrap_or_default();
    self.ask_name("Rename category", "Category name", "Press Enter to rename the category.", &initial, window, cx, move |this, name, _, cx| {
      this.projects.rename_category(&id, name);
      this.persist_projects();
      cx.notify();
      Ok(())
    });
  }

  /// Remove the project group from the profile's organization.
  pub(crate) fn delete_category(&mut self, id: &str, cx: &mut Context<Self>) {
    self.projects.remove_category(id);
    self.persist_projects();
    cx.notify();
  }

  /// Update the project ordering or category when a row is moved.
  pub(crate) fn move_project(&mut self, path: &Path, category: Option<&str>, cx: &mut Context<Self>) {
    self.projects.set_category(path, category);
    self.persist_projects();
    cx.notify();
  }

  /// The projects and categories the project menu shows.
  pub(crate) fn project_list(&self) -> &ProjectList {
    &self.projects
  }

  /// Moves a project up or down among the projects of its category.
  pub(crate) fn move_project_by(&mut self, path: &Path, delta: isize, cx: &mut Context<Self>) {
    self.projects.move_project_by(path, delta);
    self.persist_projects();
    cx.notify();
  }

  /// Moves a category up or down in the menu.
  pub(crate) fn move_category_by(&mut self, id: &str, delta: isize, cx: &mut Context<Self>) {
    self.projects.move_category_by(id, delta);
    self.persist_projects();
    cx.notify();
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

  /// Asks the service, off the interface thread, whether the repository the active project's remote names has another name now.
  /// The answer is kept per project and shown in the project settings and on their button.
  pub(super) fn check_remote_rename(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let accounts = self.settings.read(cx).accounts.clone();
    let service_root = root.clone();
    let work = cx.background_executor().spawn(async move {
      let url = ws_git::remote_url(&service_root)?;
      let (connection, repository) = accounts.for_remote(&url, &accounts.keychain())?;
      // A service that no longer knows the old name answers with an error: nothing to tell then.
      let name = ws_hosting::current_name(&connection, &repository).ok()?;
      if name.eq_ignore_ascii_case(&repository.name) {
        return None;
      }
      let new_url = ws_hosting::renamed_url(&url, &repository.name, &name)?;
      Some(RenamedRemote {
        service: connection.account.provider.label().into(),
        old_full_name: repository.full_name(),
        old_name: repository.name,
        new_name: name,
        new_url,
      })
    });
    cx.spawn(async move |this, cx| {
      let found = work.await;
      let _ = this.update(cx, |this, cx| {
        match &found {
          Some(renamed) => this.renamed_remotes.insert(root.clone(), renamed.clone()),
          None => this.renamed_remotes.remove(&root),
        };
        if let Some(settings) = &this.project_settings {
          settings.update(cx, |settings, cx| settings.set_renamed(found, cx));
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Points the remote at the repository's new address and, when the project was named like the old repository, names the project
  /// like the new one. The folder on disk is left alone.
  fn sync_renamed_remote(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(renamed) = self.renamed_remotes.get(&path).cloned() else { return };
    if let Err(message) = ws_git::set_remote_url(&path, &renamed.new_url) {
      window.push_notification(crate::failure(format!("Could not change the Git remote: {message}")), cx);
      return;
    }
    if let Some(project) = self.projects.projects.iter().find(|project| project.path == path).cloned() {
      if project.name().eq_ignore_ascii_case(&renamed.old_name) {
        self.projects.set_appearance(&path, &renamed.new_name, project.icon.as_deref(), project.color.as_deref());
        self.persist_projects();
      }
    }
    self.renamed_remotes.remove(&path);
    if self.projects.active.as_ref() == Some(&path) {
      self.refresh_after_change(cx);
    }
    window.push_notification(Notification::info(format!("Synced with the new repository name {}.", renamed.new_name)), cx);
    self.hide_terminal(window, cx);
  }

  /// The repository a project's remote names on a service one of the connected accounts serves.
  fn hosted_repository(&self, path: &Path, cx: &App) -> Option<HostedRepository> {
    let url = ws_git::remote_url(path)?;
    let accounts = &self.settings.read(cx).accounts;
    accounts.items.iter().find_map(|account| {
      let repository = RepoRef::for_account(account, &url)?;
      Some(HostedRepository { service: account.provider.label().into(), full_name: repository.full_name(), name: repository.name })
    })
  }

  /// Asks before the repository is renamed on its service: it changes something for everyone who uses it, and it cannot be taken back
  /// from here.
  fn confirm_repository_rename(&mut self, chosen: AppearanceChosen, window: &mut Window, cx: &mut Context<Self>) {
    let Some(hosted) = self.hosted_repository(&chosen.path, cx) else {
      // The account was disconnected since the page opened: the rest of the settings are still saved.
      let chosen = AppearanceChosen { rename_repository: false, ..chosen };
      self.apply_project_settings(chosen, None, window, cx);
      return;
    };
    let workspace = cx.entity();
    let (title, description) = (
      SharedString::from(format!("Rename the repository on {}?", hosted.service)),
      SharedString::from(format!(
        "{} will be renamed to {} on {}. Anyone who cloned it has to update their remote address; this project's remote is updated for you.",
        hosted.full_name,
        chosen.name.trim(),
        hosted.service
      )),
    );
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chosen) = (workspace.clone(), chosen.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).width(px(460.)).confirm().ok_text("Rename").on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| this.rename_repository_then_save(chosen.clone(), window, cx));
          true
        },
      )
    });
  }

  /// Renames the repository on its service in the background; only when that worked are the settings applied, with the remote pointing
  /// at the new address. A refusal changes nothing.
  fn rename_repository_then_save(&mut self, chosen: AppearanceChosen, window: &mut Window, cx: &mut Context<Self>) {
    let accounts = self.settings.read(cx).accounts.clone();
    let path = chosen.path.clone();
    let new_name = chosen.name.trim().to_string();
    let work = cx.background_executor().spawn(async move {
      let url = ws_git::remote_url(&path).ok_or("The project has no Git remote.")?;
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Accounts.")?;
      let name = ws_hosting::rename_repository(&connection, &repository, &new_name)?;
      let renamed = ws_hosting::renamed_url(&url, &repository.name, &name).ok_or("The remote address does not name the repository.")?;
      Ok::<_, String>(renamed)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| match result {
        Ok(url) => this.apply_project_settings(chosen, Some(url), window, cx),
        Err(message) => window.push_notification(crate::failure(format!("Could not rename the repository: {message}")), cx),
      });
    })
    .detach();
  }

  /// Saves what the settings view chose. `remote` is the new remote address when the repository was just renamed on its service;
  /// otherwise the address typed in the view, if it changed, is used. The remote is changed first: if that fails, nothing else is.
  fn apply_project_settings(&mut self, chosen: AppearanceChosen, remote: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    let remote = remote.or_else(|| chosen.remote.clone());
    if let Some(url) = &remote {
      if let Err(message) = ws_git::set_remote_url(&chosen.path, url) {
        window.push_notification(crate::failure(format!("Could not change the Git remote: {message}")), cx);
        return;
      }
    }
    let mut path = chosen.path.clone();
    if chosen.rename_folder {
      match self.rename_project_folder(&chosen.path, chosen.name.trim(), cx) {
        Ok(moved) => path = moved,
        Err(message) => {
          window.push_notification(crate::failure(format!("Could not rename the folder: {message}")), cx);
          return;
        }
      }
    }
    self.projects.set_appearance(&path, &chosen.name, chosen.icon.as_deref(), chosen.color.as_deref());
    self.persist_projects();
    if chosen.rename_folder {
      self.clear_project_scripts(&chosen.path, cx);
      self.terminal_tabs.remove(&chosen.path);
      self.views.remove(&chosen.path);
    }
    if self.projects.active.as_ref() == Some(&path) {
      self.refresh_after_change(cx);
      if chosen.rename_folder {
        self.ensure_terminal(window, cx);
      }
    }
    window.push_notification(
      Notification::info(if chosen.rename_repository { "Project settings saved and the repository renamed." } else { "Project settings saved." }),
      cx,
    );
    self.hide_terminal(window, cx);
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
    let view = after.as_ref().and_then(|root| self.views.remove(root)).unwrap_or_default();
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

  /// Makes the index of the open project ready in the background: the saved one is checked and used, or the tree is walked once and
  /// saved. Searching the project then starts from a ready list of files.
  pub(crate) fn warm_index(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      self.index_task = Task::ready(());
      return;
    };
    let work = cx.background_executor().spawn(async move {
      ws_index::ProjectIndex::open(&ws_storage::index_dir(), &root);
    });
    self.index_task = cx.spawn(async move |_, _| work.await);
  }

  /// Shows what a change made (a file moved or deleted, a branch renamed, a merge) without waiting for the Git status: the folder tree is
  /// read at once and the status follows from the background.
  pub(super) fn refresh_after_change(&mut self, cx: &mut Context<Self>) {
    self.reload_rows(cx);
    self.refresh_with_explorer_reveal(None, cx);
  }

  /// Reads only the folder tree again, off the interface thread, for a folder that was opened or closed: it needs neither the Git status
  /// (which takes long in a repository with many changes) nor to wait for it. The chevron turns at once; the rows follow.
  pub(super) fn reload_rows(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let expanded = self.expanded.clone();
    let work = cx.background_executor().spawn({
      let (root, expanded) = (root.clone(), expanded.clone());
      async move { explorer::rows(&root, &expanded) }
    });
    cx.spawn(async move |this, cx| {
      let rows = work.await;
      let _ = this.update(cx, |this, cx| {
        // Another folder may have been opened or closed, or the project changed, while this was reading: that read is the one that counts.
        if this.projects.active.as_ref() == Some(&root) && this.expanded == expanded && this.rows != rows {
          this.rows = rows;
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Finds the projects whose folder was deleted or moved, off the interface thread. They stay in the list: opening one shows what can be
  /// done (locate the folder, clone it again, remove the project). A project whose folder came back is shown again.
  pub(super) fn sync_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.syncing || self.projects.projects.is_empty() {
      return;
    }
    self.syncing = true;
    let list = self.projects.clone();
    let work = cx.background_executor().spawn(async move { list.missing_paths() });
    cx.spawn_in(window, async move |this, cx| {
      let missing: HashSet<PathBuf> = work.await.into_iter().collect();
      let _ = this.update_in(cx, |this, window, cx| {
        this.syncing = false;
        if this.missing_projects == missing {
          return;
        }
        let returned = this.projects.active.as_ref().is_some_and(|root| this.missing_projects.contains(root) && !missing.contains(root));
        this.missing_projects = missing;
        if returned {
          this.refresh_after_change(cx);
          this.ensure_terminal(window, cx);
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Reads the repository and the folder tree off the interface thread and shows them only if they changed.
  pub(super) fn refresh_in_background(&mut self, cx: &mut Context<Self>) {
    self.refresh_with_explorer_reveal(None, cx);
  }

  /// Colors the diffs of the files that just got changes (or whose change differs), in the background, so opening one finds its colors
  /// ready. Files whose change is the same as before are not touched: their hunks are still in the cache.
  fn warm_new_changes(&self, root: &Path, git: Option<&ws_git::Summary>, cx: &mut Context<Self>) {
    const MOST_FILES: usize = 12;
    let Some(git) = git else { return };
    // Looked up by path: asking a list of thousands of changes about each of thousands would stop the interface.
    let known: HashMap<&Path, &ws_git::Change> =
      self.git.iter().flat_map(|git| git.changes.iter()).map(|change| (change.path.as_path(), change)).collect();
    let files: Vec<PathBuf> = git
      .changes
      .iter()
      .filter(|change| known.get(change.path.as_path()) != Some(change))
      .map(|change| change.path.clone())
      .take(MOST_FILES)
      .collect();
    if files.is_empty() {
      return;
    }
    let (root, theme) = (root.to_path_buf(), crate::diff_view::highlight_theme(cx));
    cx.background_executor()
      .spawn(async move {
        for file in files {
          if let Ok(patch) = ws_git::file_diff(&root, &file) {
            crate::diff_view::warm(&theme, &patch);
          }
        }
      })
      .detach();
  }

  /// Refresh project data while preserving the path that should be shown in the Explorer.
  pub(super) fn refresh_with_explorer_reveal(&mut self, reveal: Option<(PathBuf, ScrollStrategy)>, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // Git's checkout is not a stable snapshot for the normal repository and Explorer refresh.
    if self.clone_work.as_ref().is_some_and(|work| work.root == root) {
      return;
    }
    // One read at a time: a request that comes while one runs waits and is served by a single follow-up.
    if self.refresh_gate.request(reveal.clone()) {
      self.start_refresh(root, reveal, cx);
    }
  }

  /// Starts the read the gate allowed. Its end serves whatever waited for it.
  fn start_refresh(&mut self, root: PathBuf, reveal: Option<(PathBuf, ScrollStrategy)>, cx: &mut Context<Self>) {
    let expanded = self.expanded.clone();
    self.refresh_started += 1;
    let epoch = self.refresh_started;
    let work = cx.background_executor().spawn({
      let (root, expanded) = (root.clone(), expanded.clone());
      async move {
        // Every two seconds: only a slow or failed round is worth a line in the log.
        ws_activity::timed_quiet(
          "ui",
          REFRESH_NOTABLE_MS,
          || format!("refresh {} (git status + folder tree)", root.display()),
          || (ws_git::summary(&root), explorer::rows(&root, &expanded), ws_git::history_stamp(&root), ws_storage::ProjectConfig::load(&root)),
          |(git, rows, _, _)| match git {
            Some(_) => format!("ok, {} rows", rows.len()),
            None => format!("failed: not a Git repository, {} rows", rows.len()),
          },
        )
      }
    });
    cx.spawn(async move |this, cx| {
      let (git, rows, stamp, config) = work.await;
      let _ = this.update(cx, |this, cx| {
        // Requests that waited for this read are served now, for whichever project is open by then. This runs before the checks
        // below, which may leave early.
        if let Some(waited) = this.refresh_gate.finish() {
          match this.projects.active.clone() {
            Some(active) => this.start_refresh(active, waited, cx),
            // Nothing is open any more, so nothing is left to read; the gate must not stay busy.
            None => {
              this.refresh_gate.finish();
            }
          }
        }
        // A newer read has already been shown: this one is out of date.
        if epoch < this.refresh_shown {
          return;
        }
        this.refresh_shown = epoch;
        // A change of the config folder (a pull brings a new one, someone edits a file) is followed without opening the project again.
        if this.projects.active.as_ref() == Some(&root) && this.project_config != config {
          this.apply_project_config(config, cx);
        }
        if this.settling.is_some_and(|waited| epoch >= waited) {
          this.settling = None;
          cx.notify();
        }
        // Explorer expansion affects only the tree. Apply fresh Git status even if a folder changed while the read was running.
        if this.projects.active.as_ref() == Some(&root) && this.git != git {
          this.warm_new_changes(&root, git.as_ref(), cx);
          // Preserve unchecked files that remain changed and forget selections for rows that disappeared.
          if let Some(status) = git.as_ref().filter(|_| !this.excluded.is_empty()) {
            let changed: HashSet<_> = status.changes.iter().map(|change| &change.path).collect();
            this.excluded.retain(|path| changed.contains(path));
          }
          // The picker excludes the checked-out branch and measures every row against it.
          let branch_changed = this.git.as_ref().map(|git| &git.branch) != git.as_ref().map(|git| &git.branch);
          this.set_git_summary(git, cx);
          if branch_changed {
            this.reload_compare_choices(cx);
          }
          this.remember_remote();
          // The views of the extensions follow the repository that is open, shown or not.
          this.sync_contributed(cx);
          cx.notify();
        }
        // A tree read only matches the project and the folder expansion it started with.
        if this.projects.active.as_ref() == Some(&root) && this.expanded == expanded && this.rows != rows {
          this.rows = rows;
          cx.notify();
        }
        if let Some((path, strategy)) = &reveal {
          if this.projects.active.as_ref() == Some(&root)
            && this.sidebar_tab == SidebarTab::Explorer
            && this.selected_entry.as_deref() == Some(path.as_path())
          {
            this.scroll_to_explorer_entry(path, *strategy);
            cx.notify();
          }
        }
        // Refresh the list when branch tips or tag refs change, including a fetch that only brings in tags.
        if this.projects.active.as_ref() == Some(&root) {
          let history_changed = this.history_stamp != stamp;
          this.history_stamp = stamp;
          // Retry a failed read even when the refs stay the same.
          if (history_changed || this.history_error.is_some()) && this.sidebar_tab == SidebarTab::Git && this.git_view == GitView::History {
            this.refresh_history(cx);
          }
        }
        this.sync_menus(false, cx);
        // While the project menu is open, what each project holds is kept up to date; otherwise the favorites' tabs are, less often.
        if this.projects_menu_open {
          this.load_project_status(true, cx);
        } else if this.project_status_read.is_none_or(|read| read.elapsed() >= FAVORITE_STATUS_INTERVAL) {
          this.load_project_status(false, cx);
        }
        if this.all_changes_open
          && this.sidebar_tab == SidebarTab::Git
          && this.git_view == GitView::Changes
          && this.projects.active.as_ref() == Some(&root)
        {
          this.all_changes.update(cx, |view, cx| view.reload(root.clone(), cx));
        }
        // The file shown in the Changes view was edited, saved or committed elsewhere: show what it is now.
        if let Some(file) = this.selected_change.clone() {
          if this.git.as_ref().is_some_and(|git| git.changes.iter().any(|change| change.path == file)) {
            this.change_view.update(cx, |view, cx| view.reload(cx));
          } else {
            this.selected_change = None;
          }
        }
      });
    })
    .detach();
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
