//! Changed files: viewing, discarding and committing.

use super::*;

impl Workspace {
  /// Switch between an individual file diff and the combined patch.
  pub(super) fn toggle_all_changes(&mut self, _: &ToggleAllChanges, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.all_changes_open = !self.all_changes_open;
    if self.all_changes_open {
      self.selected_change = None;
      self.hide_terminal(window, cx);
      self.all_changes.update(cx, |view, cx| view.reload(root, cx));
    }
    cx.notify();
  }

  /// Shows the changes of a changed file in the main area, in place of the editor. Choosing another file replaces them.
  pub(super) fn open_change(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    if self.all_changes_open {
      // The list on the left is the table of contents of the all-changes view: choosing a file scrolls to it.
      let path = file.to_string_lossy().into_owned();
      self.all_changes.update(cx, |view, cx| view.scroll_to(&path, cx));
      self.selected_change = Some(file);
      cx.notify();
      return;
    }
    self.all_changes_open = false;
    // Choosing the file already shown leaves its diff (and scroll position) alone.
    if self.selected_change.as_ref() != Some(&file) {
      let change = self.change_of(&file);
      self.change_view.update(cx, |view, cx| view.show(root, file.clone(), change.as_ref(), cx));
    }
    self.selected_change = Some(file);
    self.selected_entry = None;
    cx.notify();
  }

  /// The change of a changed file: its kind, and where it was before when it was renamed.
  pub(super) fn change_of(&self, file: &Path) -> Option<ws_git::Change> {
    self.git.as_ref()?.changes.iter().find(|change| change.path == file).cloned()
  }

  /// Opens a changed file itself, not its diff, in the editor.
  pub(crate) fn open_change_in_editor(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    match ws_git::workdir_file(&root, file).filter(|path| path.is_file()) {
      Some(path) => self.reveal_file(root, path, window, cx),
      None => window.push_notification(crate::failure(format!("{} is not on the disk.", file.display())), cx),
    }
  }

  /// Reveal the selected working-tree path through the system file manager.
  pub(super) fn show_change_in_finder(root: PathBuf, file: PathBuf, window: &mut Window, cx: &mut App) {
    // Windows and Linux have no `open` program: the toolkit shows the file, or the closest folder that still exists.
    if !cfg!(target_os = "macos") {
      let lookup = cx.background_executor().spawn(async move {
        let path = ws_git::workdir_file(&root, &file)?;
        path.ancestors().find(|found| found.exists()).map(|found| found.to_path_buf())
      });
      window
        .spawn(cx, async move |cx| {
          let found = lookup.await;
          let _ = cx.update(|window, cx| match found {
            Some(path) => cx.reveal_path(&path),
            None => window.push_notification(crate::failure("No containing folder is available."), cx),
          });
        })
        .detach();
      return;
    }
    let work = cx.background_executor().spawn(async move {
      let path = ws_git::workdir_file(&root, &file).ok_or("The repository's working folder is unavailable.")?;
      let mut command = std::process::Command::new("/usr/bin/open");
      if path.exists() {
        command.arg("-R").arg(path);
      } else {
        let folder = path.parent().and_then(|parent| parent.ancestors().find(|folder| folder.is_dir()));
        command.arg(folder.ok_or("No containing folder is available.")?);
      }
      let result = command.output().map_err(|error| error.to_string())?;
      if result.status.success() {
        return Ok(());
      }
      let error = String::from_utf8_lossy(&result.stderr);
      Err(if error.trim().is_empty() { result.status.to_string() } else { error.trim().to_owned() })
    });
    window
      .spawn(cx, async move |cx| {
        if let Err(error) = work.await {
          let _ = cx.update(|window, cx| window.push_notification(crate::failure(format!("Could not show the file in Finder. {error}")), cx));
        }
      })
      .detach();
  }

  /// Confirms the exact set of files before starting an irreversible discard.
  pub(super) fn confirm_discard_changes(&self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    if files.is_empty() || self.committing || self.discarding {
      return;
    }
    if let Some(operation) = self.git.as_ref().map(|git| git.operation).filter(|operation| *operation != ws_git::Operation::Idle) {
      self.explain_discard_blocked(operation, window, cx);
      return;
    }
    let count = files.len();
    let (title, description) = if let [file] = files.as_slice() {
      (
        format!("Discard changes to {}?", file.display()),
        "Staged and unstaged changes will be lost. New files will be deleted. This cannot be undone.".to_owned(),
      )
    } else {
      let mut names = files.iter().take(5).map(|file| file.display().to_string()).collect::<Vec<_>>().join("\n");
      if count > 5 {
        names.push_str(&format!("\n… and {} more", count - 5));
      }
      (
        format!("Discard changes to {count} files?"),
        format!("Staged and unstaged changes will be lost. New files will be deleted. This cannot be undone.\n\n{names}"),
      )
    };
    let workspace = cx.entity();
    let (title, description) = (SharedString::from(title), SharedString::from(description));
    // The dialog is built again at every frame: it shares the list (which can hold thousands of files) instead of copying it.
    let files = std::rc::Rc::new(files);
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, root, files) = (workspace.clone(), root.clone(), files.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(description.clone())
        .width(px(430.))
        .confirm()
        .ok_text("Discard")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.discard_changes(root.clone(), files.to_vec(), window, cx));
          true
        })
    });
  }

  /// Files cannot be discarded one by one while a Git operation runs: restoring them would silently drop what the operation
  /// brought in. Offers the way out instead: the merge resolver (which can abort) or aborting the operation.
  fn explain_discard_blocked(&self, operation: ws_git::Operation, window: &mut Window, cx: &mut Context<Self>) {
    let is_merge = operation == ws_git::Operation::Merge;
    let title = SharedString::from(format!("{} in progress", operation.label()));
    let description = SharedString::from(if is_merge {
      "Changes cannot be discarded while a merge is in progress. To get rid of them, abort the merge: the repository returns to its state before the merge."
    } else if operation.can_resume() {
      "Changes cannot be discarded while this operation is in progress. Abort it to return to the state before it."
    } else {
      "Changes cannot be discarded while this operation is in progress. Finish it in the terminal first."
    });
    let can_act = is_merge || operation.can_resume();
    let workspace = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let workspace = workspace.clone();
      let alert = alert.centered_modal().title(title.clone()).description(description.clone());
      if !can_act {
        return alert;
      }
      alert.confirm().ok_text(if is_merge { "Open merge…" } else { "Abort…" }).on_ok(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| {
          if is_merge {
            this.merge_compare(window, cx);
          } else {
            this.abort_git_operation(&crate::AbortGitOperation, window, cx);
          }
        });
        true
      })
    });
  }

  /// Confirm and discard the selected paths in the active project.
  pub(super) fn discard_changes(&mut self, root: PathBuf, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    if self.committing || self.discarding || self.projects.active.as_ref() != Some(&root) {
      return;
    }
    self.discarding = true;
    let work_root = root.clone();
    let work = cx.background_executor().spawn(async move {
      let result = ws_git::discard_many(&work_root, &files);
      let workdir = ws_git::workdir_file(&work_root, Path::new(""));
      (files, result, workdir)
    });
    cx.spawn_in(window, async move |this, cx| {
      let (files, result, workdir) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.discarding = false;
        let active = this.projects.active.as_ref() == Some(&root);
        let failures = match result {
          Ok(failures) => failures,
          Err(error) => {
            // An index error can follow a successful checkout, so read status again even when discard reports an error.
            this.refresh_job_status(&root, cx);
            window.push_notification(crate::failure(this.say_where(&root, error)), cx);
            cx.notify();
            return;
          }
        };
        let failed: HashSet<&PathBuf> = failures.iter().map(|(file, _)| file).collect();
        let discarded: HashSet<PathBuf> = files.iter().filter(|file| !failed.contains(file)).cloned().collect();
        // Only the files that are open need their editors told: going through every discarded file would stop the interface for as long as
        // there are files.
        if let Some(workdir) = &workdir {
          for panel in this.editor_panels() {
            let open = panel.read(cx).open_paths();
            panel.update(cx, |editor, cx| {
              for path in open {
                let Ok(relative) = path.strip_prefix(workdir) else { continue };
                if discarded.contains(relative) && !editor.is_dirty(&path) {
                  editor.forget(&path, cx);
                }
              }
            });
          }
        }
        if active {
          this.excluded.retain(|file| !discarded.contains(file));
          if this.selected_change.as_ref().is_some_and(|file| discarded.contains(file)) {
            this.selected_change = None;
          }
        }
        // Refresh the working tree while keeping the changes list available, including any files whose discard failed.
        this.refresh_job_status(&root, cx);
        let count = discarded.len();
        if let Some((file, error)) = failures.first() {
          window.push_notification(crate::failure(format!("Discarded {count} of {} files. {}: {error}", count + failures.len(), file.display())), cx);
        } else {
          let message = if count == 1 { "Discarded changes to 1 file.".to_owned() } else { format!("Discarded changes to {count} files.") };
          window.push_notification(Notification::info(message), cx);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  /// Collect the paths currently checked for a selected-file commit.
  pub(super) fn selected_commit_files(&self, git: &ws_git::Summary) -> Vec<PathBuf> {
    git
      .changes
      .iter()
      .filter(|change| !self.excluded.contains(&change.path))
      .flat_map(|change| std::iter::once(change.path.clone()).chain(change.from.clone()))
      .collect()
  }

  /// The summary a commit gets when the box is left empty, in the form the user's commit rule asks for.
  pub(super) fn suggested_commit_summary(&self, staged: bool, cx: &App) -> String {
    let Some(git) = self.git.as_ref() else { return String::new() };
    let chosen: Vec<&ws_git::Change> =
      git.changes.iter().filter(|change| if staged { change.staged } else { !self.excluded.contains(&change.path) }).collect();
    let summary = ws_git::suggested_summary(&chosen);
    if summary.is_empty() || !self.settings.read(cx).preferences.conventional_commits {
      summary
    } else {
      format!("chore: {}", summary.to_lowercase())
    }
  }

  /// Apply the selected staging or unstaging request and refresh the Git view.
  pub(super) fn stage_change(&mut self, request: &crate::change_view::StageRequest, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&request.root)
      || self.stage_task.is_some()
      || self.committing
      || self.discarding
      || self.merge_task.is_some()
      || self.switching_branch.is_some()
      || self.remote_work.is_some()
      || self.stash_task.is_some()
    {
      return;
    }
    let (root, files, side, hunk) = (request.root.clone(), request.files.clone(), request.side, request.hunk.clone());
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::change_index_hunks(&root, &files, side, hunk.as_ref().map(|(diff, positions)| (diff.as_ref(), positions.as_slice()))) }
    });
    self.stage_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.stage_task = None;
        if this.settle_job(&root, cx) {
          this.change_view.update(cx, |view, cx| view.reload(cx));
        }
        if let Err(message) = result {
          window.push_notification(crate::failure(this.say_where(&root, message)), cx);
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Start a commit using the contents already in Git's index.
  pub(super) fn commit_staged_changes(&mut self, _: &crate::CommitStagedChanges, window: &mut Window, cx: &mut Context<Self>) {
    self.run_commit(true, git_panel::AfterCommit::Stay, window, cx);
  }

  /// Commits the changed files that are ticked, with the summary and description typed below the list.
  pub(super) fn commit_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.run_commit(false, git_panel::AfterCommit::Stay, window, cx);
  }

  /// Commits the chosen files and goes on with what was asked for.
  pub(super) fn commit_then(&mut self, after: git_panel::AfterCommit, window: &mut Window, cx: &mut Context<Self>) {
    self.run_commit(false, after, window, cx);
  }

  /// Run the commit operation for this project and apply its result when it completes.
  fn run_commit(&mut self, staged: bool, after: git_panel::AfterCommit, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.committing || self.discarding || self.stage_task.is_some() || git.operation != ws_git::Operation::Idle || self.merge_task.is_some() {
      return;
    }
    if staged && !git.changes.iter().any(|change| change.staged) {
      return;
    }
    let files = if staged { Vec::new() } else { self.selected_commit_files(git) };
    let (mut summary, description) = self.commit_parts(cx);
    // An empty box does not stop the commit: the line the panel shows under it is used.
    if summary.is_empty() {
      summary = self.suggested_commit_summary(staged, cx);
    }
    // The rule is the user's own, so it is checked before anything is staged or any hook runs.
    if self.settings.read(cx).preferences.conventional_commits {
      if let Err(message) = ws_git::check_conventional(&summary) {
        window.push_notification(crate::failure(message), cx);
        return;
      }
    }
    self.committing = true;
    cx.notify();
    let (push, accounts) = {
      let model = self.settings.read(cx);
      (model.commitgen.git_push || after != git_panel::AfterCommit::Stay, model.accounts.clone())
    };
    let remote_url = self.git.as_ref().and_then(|git| git.sync.as_ref()).map(|sync| sync.url.clone()).unwrap_or_default();
    let work = cx.background_executor().spawn({
      let (root, files) = (root.clone(), files.clone());
      async move {
        let commit =
          if staged { ws_git::commit_staged(&root, &summary, &description)? } else { ws_git::commit(&root, &files, &summary, &description)? };
        let pushed = (push && commit.warning.is_none()).then(|| ws_git::push(&root, credentials_for_repository(&accounts, &root).as_ref(), |_| {}));
        Ok::<_, String>((commit, pushed))
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.committing = false;
        match result {
          Ok((commit, pushed)) => {
            // The diff of a file that was just committed has nothing left to show.
            if let Some(open) =
              this.selected_change.clone().filter(|open| files.contains(open) && job_scope::lands_here(this.projects.active.as_deref(), &root))
            {
              if let Some(path) = ws_git::workdir_file(&root, &open) {
                this.editor_for_path(&path, cx).update(cx, |editor, cx| {
                  if !editor.is_dirty(&path) {
                    editor.forget(&path, cx);
                  }
                });
              }
            }
            this.clear_commit_draft(&root, window, cx);
            this.refresh_job_status(&root, cx);
            if let Some(warning) = commit.warning {
              window.push_notification(crate::failure(this.say_where(&root, warning)), cx);
            }
            match pushed {
              Some(Ok(_)) if after == git_panel::AfterCommit::PullRequest && job_scope::lands_here(this.projects.active.as_deref(), &root) => {
                this.open_pull_request_form(window, cx)
              }
              None | Some(Ok(_)) => {}
              Some(Err(message)) => {
                if let Some(kind) = refusal_kind(&message) {
                  this.flag_account_issue(&remote_url, kind, cx);
                }
                this.push_remote_failure(format!("Committed {}, but the push failed: {message}", commit.id), &remote_url, window, cx)
              }
            }
          }
          Err(message) => {
            this.refresh_job_status(&root, cx);
            window.push_notification(crate::failure(this.say_where(&root, message)), cx);
          }
        }
        cx.notify();
      });
    })
    .detach();
  }
}
