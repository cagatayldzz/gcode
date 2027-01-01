//! The History view: reading commits, tags, undoing commits and comparing with another branch.

use super::{CompareGroups, CompareSide, CompareView, GitView, Workspace, HISTORY_PAGE, RECENT_BRANCHES, REFRESH_NOTABLE_MS};
use crate::job_scope::Draft;
use crate::strings::{tr, trf};
use crate::{
  components::CenteredModal as _,
  merge_dialog::{MergeDialog, MergeEvent},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
    Sizable as _, WindowExt as _,
  },
  *,
};
use ws_git::BranchRef;
impl Workspace {
  /// Switches the Git tab between the files to commit and the commits already made.
  pub(super) fn set_git_view(&mut self, view: GitView, cx: &mut Context<Self>) {
    if self.git_view == view {
      return;
    }
    self.git_view = view;
    // The Branch view lists the branches as soon as it is shown, so it never waits for a click to be useful.
    self.show_compare_list_when_needed(cx);
    // Going back and forth between the views reloads the list only when its inputs changed.
    if view != GitView::Changes && !self.history_is_current() {
      self.load_history(cx);
    }
    cx.notify();
  }

  /// Whether the list matches this project, page size, branch tips and tags (`history_stamp` is renewed by every refresh).
  pub(super) fn history_is_current(&self) -> bool {
    match (&self.history_loaded, &self.projects.active, &self.history_stamp) {
      (Some((root, limit, stamp)), Some(active), Some(now)) => root == active && *limit == self.history_limit && stamp == now,
      _ => false,
    }
  }

  /// Reads the commits of the open project off the interface thread; the first one is shown when none is chosen.
  /// The list shows a loader until the commits arrive, so a switch of branch or project is noticed.
  pub(super) fn load_history(&mut self, cx: &mut Context<Self>) {
    self.read_history(true, cx);
  }

  /// Reads the commits again without replacing the list by the loader, for the periodic refresh: the list stays as it is until
  /// the new commits differ.
  pub(super) fn refresh_history(&mut self, cx: &mut Context<Self>) {
    self.read_history(false, cx);
  }

  /// `show_loader` is off when a page is added to a list that stays on screen.
  pub(super) fn read_history(&mut self, show_loader: bool, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.history_epoch += 1;
    if show_loader && !self.history_loading {
      self.history_loading = true;
      cx.notify();
    }
    let epoch = self.history_epoch;
    let limit = self.history_limit;
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        // The periodic read (no loader) is logged only when it is slow or fails.
        ws_activity::timed_quiet(
          "ui",
          if show_loader { 0 } else { REFRESH_NOTABLE_MS },
          || format!("read history {} (limit {limit})", root.display()),
          || (ws_git::history_stamp(&root), ws_git::history(&root, limit)),
          |(_, result)| match result {
            Ok(commits) => format!("ok, {} commits", commits.len()),
            Err(error) => format!("failed: {error}"),
          },
        )
      }
    });
    cx.spawn(async move |this, cx| {
      let (stamp, found) = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.history_epoch != epoch || this.projects.active.as_ref() != Some(&root) {
          return;
        }
        // A failed read keeps the list that is shown and says why; the next refresh tries again.
        let found = match found {
          Ok(found) => {
            this.history_error = None;
            found
          }
          Err(error) => {
            this.history_error = Some(error.into());
            this.history_loaded = None;
            this.history_loading = false;
            cx.notify();
            return;
          }
        };
        this.history_loaded = stamp.map(|stamp| (root.clone(), limit, stamp));
        if this.history_loading {
          this.history_loading = false;
          cx.notify();
        }
        let known = this.selected_commit.as_ref().is_some_and(|id| found.iter().any(|commit| &commit.id == id));
        let first = found.first().map(|commit| commit.id.clone());
        // The page button depends on the limit too, so a further page that adds nothing still rebuilds the list.
        if this.history != found || this.history_list_stale() {
          this.history = found;
          this.rebuild_history(cx);
        }
        // While a comparison is shown, the commit chosen in it stays.
        if !known && this.compare.is_none() {
          match first {
            Some(id) => this.select_commit(id, cx),
            None => this.selected_commit = None,
          }
        }
      });
    })
    .detach();
  }

  /// Takes back the commit HEAD is on, from the button under the commit button.
  pub(super) fn undo_last_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let lookup = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::head_id(&root) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let Some(id) = lookup.await else { return };
      let _ = this.update_in(cx, |this, window, cx| this.undo_commit(id, window, cx));
    })
    .detach();
  }

  /// Takes the last commit back, keeping its changes: they return to the Changes view with the commit's message in the commit box.
  pub(super) fn undo_commit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::undo_commit(&root, &id) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        match result {
          Ok((summary, description)) => {
            if this.settle_job(&root, cx) {
              this.set_commit_message(&summary, &description, window, cx);
              this.selected_commit = None;
              this.git_view = GitView::Changes;
            } else {
              // The message waits in that project's box until it is opened again.
              this.retained.drafts().set(&root, Draft { summary, description });
            }
            let message = this.say_where(&root, tr("gitHistoryUndidCommit").to_string());
            window.push_notification(Notification::info(message), cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Asks for a name and tags a commit with it.
  pub(super) fn create_tag(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let short: String = id.chars().take(7).collect();
    self.ask_name(
      trf("gitHistoryCreateTag", &[&short]),
      tr("gitHistoryTagNameSuchV"),
      tr("gitHistoryPressEnter"),
      "",
      window,
      cx,
      move |this, name, window, cx| {
        let root = this.projects.active.clone().ok_or(tr("commonOpenProjectFirst"))?;
        ws_git::create_tag(&root, &id, name)?;
        this.load_history(cx);
        window.push_notification(Notification::info(trf("gitHistoryTaggedShort", &[&short, &name.trim()])), cx);
        Ok(())
      },
    );
  }

  /// Deletes a local tag after the user confirms it; the commit stays.
  pub(super) fn delete_tag(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let answer = window.prompt(
      PromptLevel::Warning,
      &trf("gitHistoryDeleteTag", &[&name]),
      Some(tr("gitHistoryOnlyLocalTag")),
      &[PromptButton::ok(tr("commonDelete")), PromptButton::cancel(tr("commonCancel"))],
      cx,
    );
    cx.spawn_in(window, async move |this, cx| {
      if answer.await != Ok(0) {
        return;
      }
      let _ = this.update_in(cx, |this, window, cx| {
        match ws_git::delete_tag(&root, &name) {
          Ok(()) => this.load_history(cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Loads the next page of commits. Only the button at the end of the History list calls it: nothing is loaded by scrolling.
  pub(super) fn load_more_history(&mut self, cx: &mut Context<Self>) {
    let more_may_exist = self.history.len() >= self.history_limit;
    if self.git_view == GitView::Changes || !more_may_exist {
      return;
    }
    self.history_limit += HISTORY_PAGE;
    self.read_history(false, cx);
  }

  /// Lists the branches when the Branch view is shown with nothing compared, which is all there is to show then. The list is read
  /// again each time, so branches made since the view was last shown are in it.
  pub(super) fn show_compare_list_when_needed(&mut self, cx: &mut Context<Self>) {
    if self.git_view != GitView::History || self.compare.is_some() {
      return;
    }
    self.compare_open = self.projects.active.is_some();
    self.reload_compare_choices(cx);
  }

  /// Opens the list of branches to choose from, reading them off the interface thread. A comparison that is shown stays until
  /// another branch is chosen, so closing the list goes back to it.
  pub(super) fn open_compare_list(&mut self, cx: &mut Context<Self>) {
    if self.compare_open {
      return;
    }
    self.compare_open = self.projects.active.is_some();
    self.reload_compare_choices(cx);
  }

  /// Read branch choices against the current HEAD while preserving the open picker and its filter.
  pub(super) fn reload_compare_choices(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|_| self.compare_open) else { return };
    self.compare_choices = None;
    self.compare_choices_epoch += 1;
    let epoch = self.compare_choices_epoch;
    self.head_repair = None;
    let hidden = self.hidden_branches(&root, self.git.as_ref().map(|git| git.branch.as_str()), cx);
    let work = cx.background_executor().spawn(async move {
      let found = ws_git::compare_choices(&root).map(|mut found| {
        found.branches.retain(|branch| !hidden.contains(&branch.name));
        found
      });
      // Only a failed read is looked into: a missing branch can be offered to be repaired.
      let repair = found.as_ref().err().and_then(|_| ws_git::head_repair(&root));
      (found, repair)
    });
    self.compare_choices_task = Some(cx.spawn(async move |this, cx| {
      let (found, repair) = work.await;
      let _ = this.update(cx, |this, cx| {
        // A later checkout or a closed picker must not receive an older branch list.
        if this.compare_choices_epoch == epoch && this.compare_open {
          this.compare_choices = Some(found.map_err(SharedString::from));
          this.head_repair = repair;
          this.compare_choices_task = None;
          cx.notify();
        }
      });
    }));
    cx.notify();
  }

  /// Carries out the offered repair of a missing branch, then reads the repository and its branches again.
  pub(super) fn repair_missing_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(repair), None) = (self.projects.active.clone(), self.head_repair.clone(), &self.head_repair_task) else { return };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::repair_head(&root, &repair) }
    });
    self.head_repair_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.head_repair_task = None;
        if let Err(error) = result {
          window.push_notification(crate::failure(error), cx);
        }
        this.settle_job(&root, cx);
        this.reload_compare_choices(cx);
      });
    }));
    cx.notify();
  }

  /// Closes the list of branches and empties the field.
  pub(super) fn close_compare_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.compare_open = false;
    self.compare_choices_task = None;
    self.compare_choices_epoch += 1;
    self.compare_filter.update(cx, |input, cx| input.set_value("", window, cx));
    window.blur(cx);
    cx.notify();
  }

  /// The branches the field's text matches, in the groups of the branch menu: the default branch, the pinned ones, the starred
  /// ones, the five with the newest commits, then the rest. The pinned keep the order they were pinned in; the others have the
  /// newest first.
  pub(super) fn matching_compare_branches(&self, cx: &App) -> CompareGroups {
    let query = self.compare_filter.read(cx).value().trim().to_lowercase();
    let fits = |branch: &BranchRef| query.is_empty() || branch.name.to_lowercase().contains(&query);
    let Some(Ok(choices)) = &self.compare_choices else { return CompareGroups::default() };
    let starred = self.projects.active.as_ref().map(|path| self.projects.favorite_branches(path)).unwrap_or_default();
    let pins = self.projects.active.as_ref().map(|path| self.projects.pinned_branches(path)).unwrap_or_default();
    // The default branch has its own place even when it was pinned before it became the default.
    let default_name = choices.default.as_ref().map(|branch| branch.name.as_str());
    let matching = choices.branches.iter().filter(|branch| fits(branch) && Some(branch.name.as_str()) != default_name).cloned().collect();
    let (pinned, rest) = crate::branch_groups::split_pinned(matching, |branch: &BranchRef| &branch.name, pins);
    let (favorites, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|branch| starred.contains(&branch.name));
    let mut rest = rest.into_iter();
    let recent: Vec<BranchRef> = rest.by_ref().take(RECENT_BRANCHES).collect();
    CompareGroups { default: choices.default.clone().filter(fits), pinned, favorites, recent, other: rest.collect() }
  }

  /// Enter in the field: compares with the first branch that matches.
  pub(super) fn choose_first_compare_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let groups = self.matching_compare_branches(cx);
    if let Some(branch) = groups.default.into_iter().chain(groups.pinned).chain(groups.favorites).chain(groups.recent).chain(groups.other).next() {
      self.choose_compare_branch(branch.name, window, cx);
    }
  }

  /// Compares the History list with a branch: the commits each side has that the other lacks, read off the interface thread.
  pub(super) fn choose_compare_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.close_compare_list(window, cx);
    self.compare = Some(CompareView { branch: name.clone(), side: CompareSide::Behind, found: None, limit: HISTORY_PAGE, loading_more: false });
    // A newer choice makes any comparison that is still being read stale.
    self.compare_epoch += 1;
    let epoch = self.compare_epoch;
    let work = cx.background_executor().spawn({
      let name = name.clone();
      async move { ws_git::compare(&root, &name, HISTORY_PAGE) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if this.compare_epoch != epoch || this.compare.as_ref().map(|view| view.branch.as_str()) != Some(name.as_str()) {
          return;
        }
        match result {
          Ok(found) => {
            let side = if found.behind.is_empty() && !found.ahead.is_empty() { CompareSide::Ahead } else { CompareSide::Behind };
            let first = match side {
              CompareSide::Behind => found.behind.first(),
              CompareSide::Ahead => found.ahead.first(),
            }
            .map(|commit| commit.id.clone());
            if let Some(view) = this.compare.as_mut() {
              view.side = side;
              view.found = Some(found);
            }
            if let Some(id) = first {
              this.select_commit(id, cx);
            }
          }
          Err(message) => {
            this.compare = None;
            this.show_compare_list_when_needed(cx);
            window.push_notification(crate::failure(message), cx);
          }
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  /// Reads the next page of the comparison. Only the button at the end of its list calls it, as in History.
  pub(super) fn load_more_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // One page at a time: a second press while the first is being read would only repeat the work.
    let Some(view) = self.compare.as_mut().filter(|view| view.found.is_some() && !view.loading_more) else { return };
    view.loading_more = true;
    let (name, limit) = (view.branch.clone(), view.limit + HISTORY_PAGE);
    // Choosing or clearing a comparison meanwhile moves the epoch on, which drops this page.
    self.compare_epoch += 1;
    let epoch = self.compare_epoch;
    let work = cx.background_executor().spawn(async move { ws_git::compare(&root, &name, limit) });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if this.compare_epoch != epoch {
          return;
        }
        let Some(view) = this.compare.as_mut() else { return };
        view.loading_more = false;
        match result {
          // The shown side and the chosen commit stay; only the lists grow.
          Ok(found) => {
            view.limit = limit;
            view.found = Some(found);
          }
          // The commits already listed stay, and the button can be pressed again.
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  /// Shows the other side of the comparison.
  pub(super) fn set_compare_side(&mut self, side: CompareSide, cx: &mut Context<Self>) {
    let Some(view) = self.compare.as_mut() else { return };
    view.side = side;
    let first = view.found.as_ref().and_then(|found| match side {
      CompareSide::Behind => found.behind.first(),
      CompareSide::Ahead => found.ahead.first(),
    });
    if let Some(id) = first.map(|commit| commit.id.clone()) {
      self.select_commit(id, cx);
    }
    cx.notify();
  }

  /// Ends the comparison and lists the branches again.
  pub(super) fn clear_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.compare = None;
    self.compare_epoch += 1;
    self.compare_filter.update(cx, |input, cx| input.set_value("", window, cx));
    self.show_compare_list_when_needed(cx);
    if let Some(id) = self.history.first().map(|commit| commit.id.clone()) {
      self.select_commit(id, cx);
    }
    cx.notify();
  }

  /// Starts the explicitly requested merge or reopens its conflict resolver.
  pub(super) fn merge_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.merge_compare_with(false, window, cx);
  }

  /// As [`Self::merge_compare`]; with `stash` the uncommitted changes are set aside first, so a merge they would block can start.
  pub(super) fn merge_compare_with(&mut self, stash: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    if self.merge_task.is_some() || self.remote_work.is_some() || self.committing || self.discarding {
      return;
    }
    let pending = git.operation == ws_git::Operation::Merge;
    if !pending && git.operation != ws_git::Operation::Idle {
      return;
    }
    let branch = self.compare.as_ref().map(|view| view.branch.clone());
    if !pending && branch.is_none() {
      return;
    }
    let work = cx.background_executor().spawn({
      let root = root.clone();
      let branch = branch.clone();
      let current = git.branch.clone();
      async move {
        if pending {
          ws_git::read_merge(&root).map(ws_git::MergeOutcome::Conflicted)
        } else if stash {
          ws_git::start_merge_over_local_changes(&root, branch.as_deref().unwrap_or_default(), &current)
        } else {
          ws_git::start_merge(&root, branch.as_deref().unwrap_or_default(), &current)
        }
      }
    });
    self.merge_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.merge_task = None;
        if !this.settle_job(&root, cx) {
          cx.notify();
          return;
        }
        match result {
          Ok(ws_git::MergeOutcome::Finished) => this.merge_completed(branch.as_deref(), window, cx),
          Ok(ws_git::MergeOutcome::Conflicted(state)) => {
            if let Some((_, dialog, _)) = this.merge_dialog.as_ref().filter(|(path, dialog, _)| path == &root && dialog.read(cx).same_merge(&state)) {
              dialog.update(cx, |dialog, cx| dialog.set_state(state, cx));
              Self::show_merge_dialog(dialog.clone(), window, cx);
              cx.notify();
              return;
            }
            // The set-aside changes wait in the stash while the conflicts are resolved.
            if stash {
              window.push_notification(Notification::info(tr("gitHistoryUncommittedChanges")), cx);
            }
            let source = if pending { tr("gitHistoryIncomingChanges").into() } else { branch.unwrap_or_default().into() };
            let dialog = cx.new(|_| MergeDialog::new(root.clone(), source, state));
            let subscription = cx.subscribe_in(&dialog, window, |this, dialog, event, window, cx| {
              if let MergeEvent::OpenFile(path) = event {
                window.close_dialog(cx);
                this.open_conflicted_file(path.as_str(), window, cx);
                return;
              }
              let source = dialog.read(cx).source().clone();
              window.close_dialog(cx);
              this.merge_dialog = None;
              this.refresh_after_change(cx);
              match event {
                MergeEvent::Completed => this.merge_completed(Some(source.as_str()), window, cx),
                MergeEvent::Aborted => window.push_notification(Notification::info(tr("gitHistoryMergeAborted")), cx),
                MergeEvent::OpenFile(_) => {}
              }
              cx.notify();
            });
            this.merge_dialog = Some((root, dialog.clone(), subscription));
            Self::show_merge_dialog(dialog, window, cx);
          }
          Err(message) => {
            let mut notification = crate::failure(message.clone());
            // Local changes in the way: offer to set them aside, merge, and then resolve the conflicts in the resolver.
            if !stash && message.contains(ws_git::LOCAL_CHANGES_IN_THE_WAY) {
              let workspace = cx.entity().downgrade();
              notification = notification.autohide(false).content(move |_, _, cx| {
                let workspace = workspace.clone();
                h_flex()
                  .pt_2()
                  .child(Button::new("stash-and-merge").label(tr("gitHistoryStashMerge")).small().primary().on_click(cx.listener(
                    move |this, _, window, cx| {
                      this.dismiss(window, cx);
                      let _ = workspace.update(cx, |workspace, cx| workspace.merge_compare_with(true, window, cx));
                    },
                  )))
                  .into_any_element()
              });
            }
            window.push_notification(notification, cx);
          }
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Show the conflict controls for the active project's merge state.
  pub(super) fn show_merge_dialog(dialog: Entity<MergeDialog>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |surface, window, _| {
      surface
        .centered_modal()
        .title(tr("commonResolveMerge"))
        .width(window.rem_size() * 42.)
        .close_button(false)
        .overlay_closable(false)
        .keyboard(false)
        .child(dialog.clone())
    });
  }

  /// Refresh Git and project views after the active merge changes state.
  pub(super) fn merge_completed(&mut self, source: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
    let target = self.git.as_ref().map_or(tr("gitHistoryCurrentBranch"), |git| git.branch.as_str());
    let source = source.unwrap_or(tr("gitHistoryIncomingChanges"));
    window.push_notification(Notification::info(trf("gitHistoryMergedSource", &[&source, &target])), cx);
    self.clear_compare(window, cx);
    self.selected_change = None;
    self.all_changes_open = false;
    self.set_git_view(GitView::Changes, cx);
    self.load_history(cx);
  }

  /// Shows a commit of the History view in the main area.
  pub(super) fn select_commit(&mut self, id: String, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.selected_commit = Some(id.clone());
    // The commit itself was chosen, so no file row under it stays marked.
    self.commit_file_chosen = false;
    self.selected_change = None;
    self.all_changes_open = false;
    self.commit_view.update(cx, |view, cx| view.show(root, id, cx));
    cx.notify();
  }
}
