//! Branch actions of the branch menu: switching with uncommitted changes (leave them on the branch or bring
//! them along), stashed changes waiting on a branch, renaming and deleting.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::radio::Radio;
use ws_git::Changes;

/// A button of a dialog that closes it and then does something.
fn dialog_button(id: &'static str, label: &'static str, primary: bool, action: impl Fn(&mut Window, &mut App) + 'static) -> Button {
  let button = Button::new(id).label(label);
  let button = if primary { button.primary() } else { button.outline() };
  button.on_click(move |_, window, cx| {
    window.close_dialog(cx);
    action(window, cx);
  })
}

impl Workspace {
  /// Switches the open project's repository to another branch (a remote one gets a local branch that follows it). With uncommitted
  /// changes it first asks what to do with them.
  pub(super) fn switch_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    cx.notify();
    let Some(git) = self.git.as_ref() else { return };
    if git.branch == name || self.switching_branch.is_some() {
      return;
    }
    // With the status unread, "no changes" would be a guess, and the switch could carry or overwrite work nobody was asked about.
    if let Some(problem) = git.problem() {
      window.push_notification(crate::failure(trf("Cannot switch branch: {problem} Refresh and try again.", &[&problem])), cx);
      return;
    }
    let Some(root) = self.projects.active.clone() else { return };
    let (current, clean) = (git.branch.clone(), git.changes.is_empty());
    self.switch_asking(root, current, clean, name, window, cx);
  }

  /// Switches the repository at `root` from `current` to `name`, asking first what to do with uncommitted changes unless it is `clean`.
  fn switch_asking(&mut self, root: PathBuf, current: String, clean: bool, name: String, window: &mut Window, cx: &mut Context<Self>) {
    if clean {
      self.run_switch(root, name, None, window, cx);
    } else {
      let target = name.clone();
      self.ask_changes(
        tr("Switch Branch"),
        tr("Switch Branch"),
        current,
        name,
        move |this, changes, window, cx| this.run_switch(root.clone(), target.clone(), Some(changes), window, cx),
        window,
        cx,
      );
    }
  }

  /// Puts the project of a new conversation on its main branch, so that new work starts from there. The project may be another one
  /// than the open one, so its state is read here, off the interface thread. Nothing happens in a folder without a repository or a
  /// local main branch. While another conversation works in the repository the branch stays: a switch would change the files under it.
  pub(super) fn switch_to_main(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.switching_branch.is_some() {
      return;
    }
    let working: Vec<PathBuf> = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| conversation.working || !conversation.waiting.is_empty())
      .map(|conversation| conversation.project.clone())
      .collect();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let main = ws_git::main_branch(&root)?;
        let summary = ws_git::summary(&root).filter(|summary| summary.branch != main)?;
        // Two projects can be folders of one repository, so the repositories are compared.
        let repository = ws_git::repository_root(&root).ok()?;
        let occupied = working.iter().any(|folder| ws_git::repository_root(folder).is_ok_and(|other| other == repository));
        Some((main, summary, occupied))
      }
    });
    // Asking for a new conversation again replaces the read that is still running.
    self.main_branch_task = Some(cx.spawn_in(window, async move |this, cx| {
      let Some((main, summary, occupied)) = work.await else { return };
      let _ = this.update_in(cx, |this, window, cx| {
        // The window of the new conversation may be gone or show another project by now, and an open dialog is answered first.
        let shown = this.composer.as_ref().is_some_and(|composer| composer.project == root);
        if !shown || this.switching_branch.is_some() || window.has_active_dialog(cx) {
          return;
        }
        if occupied {
          let message =
            trf("Stayed on {}: another conversation is working in this project. Switch to {main} when it is done.", &[&summary.branch, &main]);
          window.push_notification(Notification::info(message), cx);
          return;
        }
        // An unread status must not be taken for a clean tree.
        if let Some(problem) = &summary.status_error {
          window.push_notification(crate::failure(trf("Cannot switch to {main}: {problem}", &[&main, &problem])), cx);
          return;
        }
        this.switch_asking(root, summary.branch, summary.changes.is_empty(), main, window, cx);
      });
    }));
  }

  /// Creates a branch and switches to it. With uncommitted changes it first asks what to do with them: they come along, or stay
  /// stashed on the branch being left. Carry the favorite choice through that confirmation.
  pub(super) fn create_branch_asking(&mut self, name: String, favorite: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("Open a project first.")), cx);
      return;
    };
    // Validate before asking about changes and use the trimmed name for Git and favorites.
    let name = name.trim().to_owned();
    if let Err(message) = ws_git::check_new_branch(&root, &name) {
      window.push_notification(crate::failure(message), cx);
      return;
    }
    // The same guard as switching: an unread status must not be taken for a clean tree.
    if let Some(problem) = self.git.as_ref().and_then(|git| git.problem()) {
      window.push_notification(crate::failure(trf("Cannot create a branch: {problem} Refresh and try again.", &[&problem])), cx);
      return;
    }
    window.close_dialog(cx);
    let Some((current, clean)) = self.git.as_ref().map(|git| (git.branch.clone(), git.changes.is_empty())) else { return };
    if clean {
      self.run_create(root, name, None, favorite, window, cx);
    } else {
      let target = name.clone();
      self.ask_changes(
        tr("Create a Branch"),
        tr("Create Branch"),
        current,
        name,
        move |this, changes, window, cx| this.run_create(root.clone(), target.clone(), Some(changes), favorite, window, cx),
        window,
        cx,
      );
    }
  }

  /// Create the branch in the background and refresh its repository on completion.
  /// Save the favorite only after Git succeeds, using the repository that started the job.
  fn run_create(&mut self, root: PathBuf, name: String, changes: Option<Changes>, favorite: bool, window: &mut Window, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let result = match changes {
          Some(changes) => ws_git::create_branch_with(&root, &name, changes),
          None => ws_git::create_branch(&root, &name),
        };
        // Return the created branch name to the UI so it can save the favorite.
        result.map(|()| name)
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.settle_job(&root, cx);
        match result {
          Ok(name) if favorite => {
            this.projects.set_favorite_branch(&root, &name, true);
            this.persist_projects(cx);
          }
          Ok(_) => {}
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Asks what to do with the uncommitted changes on `current` before moving to the branch `name` (an existing one, or one about to be made):
  /// leave them on the current branch, or bring them along. `run` carries out the choice.
  #[allow(clippy::too_many_arguments)]
  fn ask_changes(
    &mut self,
    title: &'static str,
    confirm: &'static str,
    current: String,
    name: String,
    run: impl Fn(&mut Self, Changes, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let run = Rc::new(run);
    let workspace = cx.entity();
    // What the radio choice is now: it lives outside the dialog, which is built again every time it is drawn.
    let choice = Rc::new(Cell::new(Changes::Leave));
    window.open_dialog(cx, move |dialog, _, cx| {
      let palette = colors(cx);
      // Make the whole row a radio control so clicks and keyboard focus use the same target.
      let option = |id: &'static str, value: Changes, title: String, detail: &'static str| {
        let chosen = choice.get() == value;
        let choice = choice.clone();
        Radio::new(id)
          .checked(chosen)
          .accessibility_label(title.clone())
          .w_full()
          .gap_3()
          .px_3()
          .py_2p5()
          .rounded_md()
          .border_1()
          .border_color(palette.border)
          .cursor_pointer()
          .when(chosen, |row| row.bg(palette.surface))
          .child(div().text_size(FONT_SIZE).font_weight(FontWeight::MEDIUM).child(title))
          .child(div().text_color(palette.text_secondary).text_size(FONT_SIZE_SM).child(detail))
          .on_change(move |_, window, _| {
            choice.set(value);
            window.refresh();
          })
      };
      let (switch_workspace, switch_run, switch_choice) = (workspace.clone(), run.clone(), choice.clone());
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(title)
        .p_5()
        .child(
          v_flex()
            .gap_3()
            .child(
              div()
                .text_size(FONT_SIZE)
                .text_color(palette.text_secondary)
                .child(tr("Choose what to do with the uncommitted changes on this branch.")),
            )
            .child(
              v_flex()
                .gap_2()
                .child(option(
                  "switch-leave-option",
                  Changes::Leave,
                  trf("Leave my changes on {current}", &[&current]),
                  tr("Stash your changes on the current branch."),
                ))
                .child(option(
                  "switch-bring-option",
                  Changes::Bring,
                  trf("Bring my changes to {name}", &[&name]),
                  tr("Keep your changes in the working tree."),
                )),
            ),
        )
        .footer(h_flex().gap_2().justify_end().child(dialog_button("switch-cancel", tr("Cancel"), false, |_, _| {})).child(dialog_button(
          "switch-confirm",
          confirm,
          true,
          move |window, cx| {
            let changes = switch_choice.get();
            let run = switch_run.clone();
            switch_workspace.update(cx, |this, cx| run(this, changes, window, cx));
          },
        )))
    });
  }

  /// Dispatch the selected branch or stash handling strategy for the repository at `root` to the Git layer.
  fn run_switch(&mut self, root: PathBuf, name: String, changes: Option<Changes>, window: &mut Window, cx: &mut Context<Self>) {
    if self.stash_task.is_some() {
      return;
    }
    self.switching_branch = Some(name.clone());
    cx.notify();
    let work = cx.background_executor().spawn({
      let (root, name) = (root.clone(), name.clone());
      async move {
        let result = match changes {
          Some(changes) => ws_git::switch_branch_with(&root, &name, changes),
          None => ws_git::switch_branch(&root, &name),
        };
        let stashed = if result.is_ok() { ws_git::stash_ids(&root, &name) } else { Ok(Vec::new()) };
        (result, stashed)
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let (result, stashed) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.switching_branch = None;
        let here = this.settle_job(&root, cx);
        match result {
          Ok(()) => {
            // The commits of the old branch are not the ones of this one: they are read again, with the loader, when History is open
            // (otherwise the next time it is opened, which finds them out of date).
            this.history_loaded = None;
            if here && this.git_view == GitView::History {
              this.load_history(cx);
            }
            // The question acts on the open project's stash: it is asked only while the open project is the one that switched.
            if here {
              match stashed {
                Ok(ids) if !ids.is_empty() => this.ask_stashed_changes(root.clone(), name, ids, window, cx),
                Ok(_) => {}
                Err(message) => window.push_notification(crate::failure(message), cx),
              }
            }
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Show the changes saved for the branch in the current project.
  pub(super) fn show_branch_stashes(&mut self, _: &crate::ShowBranchStashes, window: &mut Window, cx: &mut Context<Self>) {
    if self.stash_task.is_some() || self.switching_branch.is_some() {
      return;
    }
    let (Some(root), Some(summary)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    let branch = summary.branch.clone();
    let work = cx.background_executor().spawn({
      let (root, branch) = (root.clone(), branch.clone());
      async move { ws_git::stash_ids(&root, &branch) }
    });
    self.stash_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.stash_task = None;
        if this.projects.active.as_ref() != Some(&root) || this.git.as_ref().is_none_or(|summary| summary.branch != branch) {
          return;
        }
        match result {
          Ok(ids) if ids.is_empty() => window.push_notification(Notification::info(tr("No stashed changes on this branch.")), cx),
          Ok(ids) => this.ask_stashed_changes(root, branch, ids, window, cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
      });
    }));
  }

  /// Let the user choose what to do with saved changes when opening a branch.
  fn ask_stashed_changes(&self, root: PathBuf, branch: String, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    use gpui_kit::component::dialog::DialogFooter;
    use gpui_kit::component::scroll::ScrollableElement as _;

    let workspace = cx.entity().downgrade();
    let description: SharedString = trf("Stashes on {branch}, newest first.", &[&branch]).into();
    window.open_alert_dialog(cx, move |dialog, _, _| {
      let rows = ids.iter().map(|id| {
        let button = |label, restore| {
          let (workspace, root, branch, stash) = (workspace.clone(), root.clone(), branch.clone(), id.clone());
          Button::new(SharedString::from(format!("stash-{label}-{id}"))).small().label(label).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let _ = workspace.update(cx, |this, cx| this.stash_action(root.clone(), branch.clone(), stash.clone(), restore, window, cx));
          })
        };
        h_flex()
          .gap_2()
          .items_center()
          .child(Label::new(SharedString::from(id.chars().take(12).collect::<String>())).flex_1())
          .child(button(tr("Restore"), true))
          .child(button(tr("Discard"), false))
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("Stashed changes"))
        .description(description.clone())
        .confirm()
        .child(v_flex().max_h_64().gap_2().children(rows).overflow_y_scrollbar())
        .footer(DialogFooter::new().child(Button::new("stash-close").label(tr("Close")).on_click(|_, window, cx| window.close_dialog(cx))))
    });
  }

  /// Apply the selected restore or discard action to a specific branch stash.
  fn stash_action(&mut self, root: PathBuf, branch: String, id: String, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.as_ref() != Some(&root) || self.stash_task.is_some() {
      return;
    }
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        if restore {
          if ws_git::summary(&root).is_none_or(|summary| summary.branch != branch) {
            return Err(tr("Switch back to the stash's branch before restoring it.").into());
          }
          ws_git::restore_stash_by_id(&root, &branch, &id)
        } else {
          ws_git::discard_stash_by_id(&root, &branch, &id)
        }
      }
    });
    self.stash_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.stash_task = None;
        this.settle_job(&root, cx);
        match result {
          Ok(()) => {
            let message = if restore { tr("Stashed changes restored.") } else { tr("Stashed changes discarded.") };
            window.push_notification(Notification::info(this.say_where(&root, message.to_string())), cx)
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    }));
  }

  /// Asks for a new name for a local branch and renames it.
  pub(super) fn rename_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    cx.notify();
    self.ask_name(
      tr("Rename branch"),
      tr("New branch name"),
      tr("Press Enter to rename the branch."),
      &name.clone(),
      window,
      cx,
      move |this, new_name, window, cx| {
        let root = this.projects.active.clone().ok_or(tr("Open a project first."))?;
        ws_git::rename_branch(&root, &name, new_name)?;
        this.refresh_after_change(cx);
        window.push_notification(Notification::info(trf("Renamed {name} to {}.", &[&name, &new_name.trim()])), cx);
        Ok(())
      },
    );
  }

  /// Asks before deleting a branch. A local branch that follows a remote one can be deleted there too; a branch only a remote has
  /// (`remote`) is deleted there.
  pub(super) fn confirm_delete_branch(&mut self, name: String, remote: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    cx.notify();
    let Some(root) = self.projects.active.clone() else { return };
    if self.git.as_ref().is_some_and(|git| git.branch == name) {
      window.push_notification(crate::failure(tr("The branch you are on cannot be deleted. Switch to another branch first.")), cx);
      return;
    }
    let upstream = if remote.is_none() { ws_git::upstream_remote(&root, &name) } else { None };
    let workspace = cx.entity();
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, _| {
      let (local, both, only_remote) = (workspace.clone(), workspace.clone(), workspace.clone());
      let (local_name, both_name, remote_name) = (name.clone(), name.clone(), name.clone());
      let (both_remote, only_remote_remote) = (upstream.clone().unwrap_or_default(), remote.clone().unwrap_or_default());
      let description = match (&remote, &upstream) {
        (Some(remote), _) => trf("Delete the branch {name} on {remote}? Other people lose it too.", &[&name, &remote]),
        (None, Some(remote)) => trf("Delete the branch {name}? It also exists on {remote}, which you can delete as well.", &[&name, &remote]),
        (None, None) => trf("Delete the branch {name}? Its commits stay in the repository until Git cleans up.", &[&name]),
      };
      let buttons = h_flex().gap_2().justify_end().child(dialog_button("branch-delete-cancel", tr("Cancel"), false, |_, _| {}));
      let buttons = if remote.is_some() {
        buttons.child(dialog_button("branch-delete-remote", tr("Delete on Remote"), true, move |window, cx| {
          let (name, remote) = (remote_name.clone(), only_remote_remote.clone());
          only_remote.update(cx, |this, cx| this.delete_branch(name, false, Some(remote), window, cx));
        }))
      } else {
        let buttons = buttons.child(dialog_button("branch-delete-local", tr("Delete"), upstream.is_none(), move |window, cx| {
          let name = local_name.clone();
          local.update(cx, |this, cx| this.delete_branch(name, true, None, window, cx));
        }));
        if upstream.is_some() {
          buttons.child(dialog_button("branch-delete-both", tr("Delete Here and on Remote"), true, move |window, cx| {
            let (name, remote) = (both_name.clone(), both_remote.clone());
            both.update(cx, |this, cx| this.delete_branch(name, true, Some(remote), window, cx));
          }))
        } else {
          buttons
        }
      };
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(trf("Delete {name}?", &[&name]))
        .p_5()
        .child(v_flex().gap_4().child(Label::new(description).text_color(muted)).child(buttons))
    });
  }

  /// Run the branch deletion requested from the branch menu.
  fn delete_branch(&mut self, name: String, local: bool, remote: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let accounts = self.settings.read(cx).accounts.clone();
    let work = cx.background_executor().spawn({
      let (root, name) = (root.clone(), name.clone());
      async move {
        if local {
          ws_git::delete_branch(&root, &name)?;
        }
        if let Some(remote) = remote {
          let credentials = credentials_for_repository(&accounts, &root);
          ws_git::delete_remote_branch(&root, &remote, &name, credentials.as_ref(), |_| {}).map_err(|error| {
            if local {
              trf("Deleted {name} here, but not on the remote: {error}", &[&name, &error])
            } else {
              error
            }
          })?;
        }
        Ok::<_, String>(())
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.settle_job(&root, cx);
        match result {
          Ok(()) => window.push_notification(Notification::info(this.say_where(&root, trf("Deleted {name}.", &[&name]))), cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }
}

/// Actions on the commits of the History list, the Amend command and the ignore rules.
impl Workspace {
  /// Asks before adding a commit that undoes another.
  pub(super) fn confirm_revert_commit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    let short: String = id.chars().take(7).collect();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, id) = (workspace.clone(), id.clone());
      alert
        .centered_modal()
        .title(trf("Revert {short}?", &[&short]))
        .description(tr("A new commit is added that undoes the changes of this one. Nothing is rewritten."))
        .confirm()
        .ok_text(tr("Revert"))
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.revert_commit(id.clone(), window, cx));
          true
        })
    });
  }

  /// Request a revert for the commit selected in history.
  fn revert_commit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    self.run_commit_action(tr("Reverted"), id, window, cx, ws_git::revert_commit);
  }

  /// Copies a commit onto another branch and leaves that branch checked out.
  pub(super) fn cherry_pick_commit(&mut self, id: String, branch: String, window: &mut Window, cx: &mut Context<Self>) {
    self
      .run_commit_action(&trf("Cherry-picked onto {branch} as", &[&branch]), id, window, cx, move |root, id| ws_git::cherry_pick(root, id, &branch));
  }

  /// Run a history action and route success or failure back to the owning project.
  fn run_commit_action(
    &mut self,
    done: &str,
    id: String,
    window: &mut Window,
    cx: &mut Context<Self>,
    action: impl FnOnce(&Path, &str) -> Result<String, String> + Send + 'static,
  ) {
    let Some(root) = self.projects.active.clone() else { return };
    let done = done.to_string();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { action(&root, &id) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        let here = this.settle_job(&root, cx);
        match result {
          Ok(short) => {
            if here {
              this.load_history(cx);
            }
            window.push_notification(Notification::info(this.say_where(&root, trf("{done} {short}.", &[&done, &short]))), cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Asks for a name and creates a branch at a commit.
  pub(super) fn branch_from_commit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let short: String = id.chars().take(7).collect();
    self.ask_name(
      trf("New branch at {short}", &[&short]),
      tr("Branch name"),
      tr("Press Enter to create the branch and switch to it."),
      "",
      window,
      cx,
      move |this, name, _, cx| {
        let root = this.projects.active.clone().ok_or(tr("Open a project first."))?;
        ws_git::branch_from_commit(&root, &id, name)?;
        this.refresh_after_change(cx);
        this.load_history(cx);
        Ok(())
      },
    );
  }

  /// Replaces the last commit with one that also has the ticked files and the message in the commit box. With an empty summary the
  /// message of the last commit is kept.
  pub(super) fn amend_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.committing || self.discarding || git.operation != ws_git::Operation::Idle || self.merge_task.is_some() {
      return;
    }
    let files = self.selected_commit_files(git);
    let (mut summary, mut description) = self.commit_parts(cx);
    self.committing = true;
    cx.notify();
    let work = cx.background_executor().spawn({
      let (root, files) = (root.clone(), files.clone());
      async move {
        if summary.trim().is_empty() {
          (summary, description) = ws_git::head_message(&root).ok_or(tr("There is no commit to amend."))?;
        }
        ws_git::amend_commit(&root, &files, &summary, &description)
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.committing = false;
        match result {
          Ok(commit) => {
            if let Some(warning) = commit.warning {
              window.push_notification(crate::failure(this.say_where(&root, warning)), cx);
            }
            this.clear_commit_draft(&root, window, cx);
            if this.refresh_job_status(&root, cx) {
              this.load_history(cx);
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

  /// Adds rules to the repository's `.gitignore`.
  pub(super) fn ignore_patterns(&mut self, patterns: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // Off the interface thread: the rules can be thousands.
    let work = cx.background_executor().spawn({
      let (root, patterns) = (root.clone(), patterns.clone());
      async move { ws_git::add_to_gitignore(&root, &patterns) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        match result {
          Ok(()) => {
            if this.projects.active.as_ref() == Some(&root) {
              this.settling = Some(this.refresh_started + 1);
              this.refresh_after_change(cx);
            }
            let what = match patterns.as_slice() {
              [one] => one.clone(),
              many => trf("{} rules", &[&many.len()]),
            };
            window.push_notification(Notification::info(trf("Added {what} to .gitignore.", &[&what])), cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }
}

impl Workspace {
  /// Adds a `Co-authored-by` line for a person to the description of the commit box, once.
  pub(super) fn add_co_author(&mut self, name: &str, email: &str, window: &mut Window, cx: &mut Context<Self>) {
    let line = format!("Co-authored-by: {name} <{email}>");
    let (summary, description) = self.commit_parts(cx);
    if description.lines().any(|existing| existing.trim().eq_ignore_ascii_case(&line)) {
      return;
    }
    let mut next = description.trim_end().to_string();
    if !next.is_empty() {
      next.push_str("\n\n");
    }
    next.push_str(&line);
    self.set_commit_message(&summary, &next, window, cx);
  }
}
