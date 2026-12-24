//! Git state: remotes, history, comparing, branches and project status.

use super::*;

impl Workspace {
  /// Offer to resume the operation currently blocking the repository.
  pub(super) fn continue_git_operation(&mut self, _: &crate::ContinueGitOperation, window: &mut Window, cx: &mut Context<Self>) {
    if let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) {
      if git.operation == ws_git::Operation::Merge {
        self.merge_compare(window, cx);
      } else if git.operation.can_resume() {
        self.run_git_operation(root, git.operation, ws_git::OperationStep::Continue, window, cx);
      }
    }
  }

  /// Offer to skip the current commit where Git supports that step.
  pub(super) fn skip_git_operation(&mut self, _: &crate::SkipGitOperation, window: &mut Window, cx: &mut Context<Self>) {
    self.confirm_git_operation(ws_git::OperationStep::Skip, window, cx);
  }

  /// Offer to abandon the active repository operation.
  pub(super) fn abort_git_operation(&mut self, _: &crate::AbortGitOperation, window: &mut Window, cx: &mut Context<Self>) {
    self.confirm_git_operation(ws_git::OperationStep::Abort, window, cx);
  }

  /// Capture the active operation and ask the user to confirm the requested step.
  fn confirm_git_operation(&self, step: ws_git::OperationStep, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(git)) = (self.projects.active.clone(), self.git.as_ref()) else { return };
    let operation = git.operation;
    if !operation.can_resume() {
      return;
    }
    let (title, description, button) = if step == ws_git::OperationStep::Abort {
      (
        format!("Abort {}?", operation.label().to_lowercase()),
        "Git will try to return to the state before the operation. Any work resolving this operation may be lost.",
        "Abort",
      )
    } else {
      ("Skip the current commit?".into(), "Git will leave out the current commit and discard any work resolving its conflicts.", "Skip")
    };
    let title: SharedString = title.into();
    let workspace = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, root) = (workspace.clone(), root.clone());
      alert.centered_modal().title(title.clone()).description(description).confirm().ok_text(button).ok_variant(ButtonVariant::Danger).on_ok(
        move |_, window, cx| {
          let _ = workspace.update(cx, |this, cx| this.run_git_operation(root.clone(), operation, step, window, cx));
          true
        },
      )
    });
  }

  /// Run a confirmed step and reload the resulting repository state.
  fn run_git_operation(
    &mut self,
    root: PathBuf,
    operation: ws_git::Operation,
    step: ws_git::OperationStep,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.projects.active.as_ref() != Some(&root)
      || self.merge_task.is_some()
      || self.remote_work.is_some()
      || self.committing
      || self.discarding
      || self.stash_task.is_some()
      || self.switching_branch.is_some()
    {
      return;
    }
    if self.has_pending_editor_changes(&root, cx) {
      window.push_notification(crate::failure("Save the affected editor files before resuming the Git operation."), cx);
      return;
    }
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::resume_operation(&root, operation, step) }
    });
    self.merge_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.merge_task = None;
        this.settle_job(&root, cx);
        match result {
          Ok(ws_git::Operation::Idle) => {
            let result = if step == ws_git::OperationStep::Abort { "aborted" } else { "finished" };
            window.push_notification(Notification::info(this.say_where(&root, format!("{} {result}.", operation.label()))), cx);
          }
          Ok(remaining) => {
            window.push_notification(Notification::info(this.say_where(&root, format!("{} is still in progress.", remaining.label()))), cx)
          }
          Err(message) => window.push_notification(crate::failure(this.say_where(&root, message)), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Does what the toolbar's button says: pulls when the remote is ahead, pushes (or publishes) when the branch is, else fetches.
  /// The button shows what git reports while it works.
  pub(super) fn sync_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.sync_remote_with(false, window, cx);
  }

  /// As [`Self::sync_remote`]; with `stash` a pull first sets the uncommitted changes aside and puts them back after.
  pub(super) fn sync_remote_with(&mut self, stash: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(sync)) = (self.projects.active.clone(), self.git.as_ref().and_then(|git| git.sync.clone())) else { return };
    if !sync.has_commits || !self.remote_sync_ready() {
      return;
    }
    self.run_remote_sync(root, sync, stash, window, cx);
  }

  /// Fetches the remote whatever the toolbar button offers: a push the remote turned down ("fetch first") needs the remote's
  /// new commits, which the button, still based on the last fetch, does not know about.
  pub(crate) fn fetch_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.run_chosen_sync(false, window, cx);
  }

  /// Pulls from the remote whatever the toolbar button offers, with the user's `pull.rebase` setting honored (see `ws_git::pull`).
  pub(crate) fn pull_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.run_chosen_sync(true, window, cx);
  }

  /// Runs a fetch (`pull` false) or a pull (`pull` true) for the open project: the cached branch status is changed to say so, and
  /// the one remote job runs as for the toolbar button, with the same progress and failure notifications.
  fn run_chosen_sync(&mut self, pull: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(root), Some(sync)) = (self.projects.active.clone(), self.git.as_ref().and_then(|git| git.sync.clone())) else { return };
    if !sync.has_commits || !sync.upstream || !self.remote_sync_ready() {
      return;
    }
    // Nothing ahead, and one commit behind for a pull: the job picks the operation from these counts.
    let chosen = ws_git::Sync { ahead: 0, behind: usize::from(pull), ..sync };
    self.run_remote_sync(root, chosen, false, window, cx);
  }

  /// Keep remote operations from overlapping each other or a branch switch or merge.
  pub(super) fn remote_sync_ready(&self) -> bool {
    self.remote_work.is_none()
      && self.merge_task.is_none()
      && self.switching_branch.is_none()
      && self.git.as_ref().is_some_and(|git| git.operation == ws_git::Operation::Idle)
  }

  /// Run the remote operation selected through the toolbar.
  fn run_remote_sync(&mut self, root: PathBuf, sync: ws_git::Sync, stash: bool, window: &mut Window, cx: &mut Context<Self>) {
    let remote = sync.remote.clone();
    let remote_url = sync.url.clone();
    let title = if sync.behind > 0 {
      format!("Pulling from {remote}")
    } else if !sync.upstream {
      "Publishing branch".to_string()
    } else if sync.ahead > 0 {
      format!("Pushing to {remote}")
    } else {
      format!("Fetching {remote}")
    };
    let pushing = sync.behind == 0 && (sync.ahead > 0 || !sync.upstream);
    let progress = Arc::new(Mutex::new(String::from(if pushing { "Preparing push…" } else { "Connecting…" })));
    let fraction = Arc::new(AtomicU32::new(0));
    // The board owns the request to stop: the button, closing the project and quitting all end the `git` programs through it.
    let (job, stop) = self.jobs.start(&root.to_string_lossy(), "remote-sync");
    let cancel = stop.token().clone();
    self.remote_work = Some(RemoteWork {
      job,
      cancel: cancel.clone(),
      root: root.clone(),
      title: title.into(),
      progress: progress.clone(),
      fraction: fraction.clone(),
      started: std::time::Instant::now(),
    });
    // The start is told in a notification at the top right, not in the Git panel.
    window
      .push_notification(Notification::info(format!("{}…", self.remote_work.as_ref().map_or_else(String::new, |work| work.title.to_string()))), cx);
    cx.notify();
    let accounts = self.settings.read(cx).accounts.clone();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      // `start` and `span` place the step in the whole run: a push is followed by a fetch.
      let report = move |start: f32, span: f32, line: &str| {
        *progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = line.to_string();
        let done = start + span * progress_fraction(line).unwrap_or(0.);
        fraction.fetch_max((done * 1000.) as u32, Ordering::Relaxed);
      };
      async move {
        let credentials = credentials_for_repository(&accounts, &root);
        // Use the cached branch status to choose the operation shown in the toolbar. Every `git` program of it can be cancelled.
        let run = || -> Result<String, String> {
          if sync.behind > 0 {
            if stash {
              ws_git::pull_over_local_changes(&root, credentials.as_ref(), |line| report(0., 1., line))
            } else {
              ws_git::pull(&root, credentials.as_ref(), |line| report(0., 1., line))
            }
          } else if sync.ahead > 0 || !sync.upstream {
            let pushed = ws_git::push(&root, credentials.as_ref(), |line| report(0., 0.85, line))?;
            report(0.85, 0.15, "Connecting…");
            ws_git::fetch(&root, credentials.as_ref(), |line| report(0.85, 0.15, line))
              .map_err(|error| format!("Push succeeded, but fetching failed: {error}"))?;
            Ok(pushed)
          } else {
            ws_git::fetch(&root, credentials.as_ref(), |line| report(0., 1., line))
          }
        };
        ws_git::with_cancel(&cancel, run)
      }
    });
    // Redraw a few times a second while git reports, so the progress text moves.
    let ticker = cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(PROGRESS_INTERVAL).await;
      if this
        .update(cx, |this, cx| {
          // The board is told how far the work is, so every kind of job reports progress the same way.
          if let Some((job, shown)) = this.remote_work.as_ref().map(|work| (work.job, work.shown())) {
            this.jobs.progress(job, shown);
            cx.notify();
          }
          this.remote_work.is_some()
        })
        .unwrap_or(false)
      {
        continue;
      }
      break;
    });
    // Retain the job on the workspace together with its progress ticker.
    self.remote_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if let Some(work) = this.remote_work.take() {
          // The board records how it ended; a stop by request is a stop, not a failure.
          this.jobs.finish(work.job, result.as_ref().map(|_| ()).map_err(Clone::clone));
          // Ended jobs are not kept: nothing reads them after the result was shown.
          this.jobs.prune();
          // The fill runs on to the right edge and goes away.
          this.remote_runs += 1;
          let run = this.remote_runs;
          this.remote_finish = Some((work.shown(), run, work.root.clone()));
          cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REMOTE_FINISH * 3 / 2).await;
            let _ = this.update(cx, |this, cx| {
              if this.remote_finish.as_ref().is_some_and(|(_, current, _)| *current == run) {
                this.remote_finish = None;
                cx.notify();
              }
            });
          })
          .detach();
        }
        // The window may show another project by now: settle the one the work was for, and say which it was.
        this.settle_job(&root, cx);
        // A pull or fetch may have brought the merge of a pushed branch.
        this.check_merged(false, cx);
        match result {
          Ok(_) => {}
          // The user asked for this, so it is not a failure. A stopped pull may still report what it left behind.
          Err(message) if message.starts_with(ws_git::CANCELLED) => {
            window.push_notification(Notification::info(this.say_where(&root, message)), cx);
          }
          Err(message) => {
            if let Some(kind) = refusal_kind(&message) {
              this.flag_account_issue(&remote_url, kind, cx);
            }
            this.push_remote_failure(this.say_where(&root, message), &remote_url, window, cx)
          }
        }
        cx.notify();
      });
      drop(ticker);
    }));
  }

  /// The address of the repository's remote and the repository it names, when a connected account serves its host: pull requests
  /// can be used.
  pub(super) fn hosted_remote(&self, cx: &App) -> Option<(String, RepoRef)> {
    let url = self.git.as_ref()?.sync.as_ref()?.url.clone();
    let accounts = &self.settings.read(cx).accounts;
    accounts.items.iter().find_map(|account| RepoRef::for_account(account, &url)).map(|repository| (url, repository))
  }

  /// Switches the Git tab between the files to commit and the commits already made.
  pub(super) fn set_git_view(&mut self, view: GitView, cx: &mut Context<Self>) {
    if self.git_view == view {
      return;
    }
    self.git_view = view;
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
  fn read_history(&mut self, show_loader: bool, cx: &mut Context<Self>) {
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
            let message = this.say_where(&root, "Undid the commit: its changes are back in Changes, with its message in the commit box.".to_string());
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
      format!("Create a tag at {short}"),
      "Tag name, such as v1.0.0",
      "Press Enter to tag the commit.",
      "",
      window,
      cx,
      move |this, name, window, cx| {
        let root = this.projects.active.clone().ok_or("Open a project first.")?;
        ws_git::create_tag(&root, &id, name)?;
        this.load_history(cx);
        window.push_notification(Notification::info(format!("Tagged {short} as {}. The tag is local until you push it.", name.trim())), cx);
        Ok(())
      },
    );
  }

  /// Deletes a local tag after the user confirms it; the commit stays.
  pub(super) fn delete_tag(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let answer = window.prompt(
      PromptLevel::Warning,
      &format!("Delete the tag {name}?"),
      Some("Only the local tag is deleted. A tag that was pushed stays on the remote."),
      &[PromptButton::ok("Delete"), PromptButton::cancel("Cancel")],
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

  /// Opens the list of branches under the compare field, reading them off the interface thread.
  pub(super) fn open_compare_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.compare_open {
      return;
    }
    // Choosing the field while a branch is shown starts a new choice.
    if self.compare.is_some() {
      self.clear_compare(window, cx);
    }
    self.compare_open = self.projects.active.is_some();
    self.reload_compare_choices(cx);
  }

  /// Read branch choices against the current HEAD while preserving the open picker and its filter.
  pub(super) fn reload_compare_choices(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|_| self.compare_open) else { return };
    self.compare_choices = None;
    self.compare_epoch += 1;
    let epoch = self.compare_epoch;
    self.head_repair = None;
    let hidden = self.hidden_branches(&root, cx);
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
        if this.compare_epoch == epoch && this.compare_open {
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
    self.compare_epoch += 1;
    self.compare_filter.update(cx, |input, cx| input.set_value("", window, cx));
    window.blur(cx);
    cx.notify();
  }

  /// The branches the field's text matches, in the groups of the branch menu: the default branch, the starred ones, the five with the
  /// newest commits, then the rest. Each group has the newest first.
  pub(super) fn matching_compare_branches(&self, cx: &App) -> CompareGroups {
    let query = self.compare_filter.read(cx).value().trim().to_lowercase();
    let fits = |branch: &BranchRef| query.is_empty() || branch.name.to_lowercase().contains(&query);
    let Some(Ok(choices)) = &self.compare_choices else { return CompareGroups::default() };
    let starred = self.projects.active.as_ref().map(|path| self.projects.favorite_branches(path)).unwrap_or_default();
    let (favorites, rest): (Vec<_>, Vec<_>) =
      choices.branches.iter().filter(|branch| fits(branch)).cloned().partition(|branch| starred.contains(&branch.name));
    let mut rest = rest.into_iter();
    let recent: Vec<BranchRef> = rest.by_ref().take(RECENT_BRANCHES).collect();
    CompareGroups { default: choices.default.clone().filter(fits), favorites, recent, other: rest.collect() }
  }

  /// Enter in the field: compares with the first branch that matches.
  pub(super) fn choose_first_compare_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let groups = self.matching_compare_branches(cx);
    if let Some(branch) = groups.default.into_iter().chain(groups.favorites).chain(groups.recent).chain(groups.other).next() {
      self.choose_compare_branch(branch.name, window, cx);
    }
  }

  /// Compares the History list with a branch: the commits each side has that the other lacks, read off the interface thread.
  pub(super) fn choose_compare_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.close_compare_list(window, cx);
    self.compare = Some(CompareView { branch: name.clone(), side: CompareSide::Behind, found: None });
    self.compare_filter.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
    let epoch = self.compare_epoch;
    let work = cx.background_executor().spawn({
      let name = name.clone();
      async move { ws_git::compare(&root, &name) }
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
            window.push_notification(crate::failure(message), cx);
          }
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

  /// Goes back from a comparison to the plain History list.
  pub(super) fn clear_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.compare = None;
    self.compare_epoch += 1;
    self.compare_filter.update(cx, |input, cx| input.set_value("", window, cx));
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
              window
                .push_notification(Notification::info("Your uncommitted changes are kept in this branch's stash. Restore them after the merge."), cx);
            }
            let source = if pending { "incoming changes".into() } else { branch.unwrap_or_default().into() };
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
                MergeEvent::Aborted => window.push_notification(Notification::info("Merge aborted."), cx),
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
                  .child(Button::new("stash-and-merge").label("Stash and merge").small().primary().on_click(cx.listener(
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
        .title("Resolve merge conflicts")
        .width(window.rem_size() * 42.)
        .close_button(false)
        .overlay_closable(false)
        .keyboard(false)
        .child(dialog.clone())
    });
  }

  /// Refresh Git and project views after the active merge changes state.
  pub(super) fn merge_completed(&mut self, source: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
    let target = self.git.as_ref().map_or("the current branch", |git| git.branch.as_str());
    let source = source.unwrap_or("incoming changes");
    window.push_notification(Notification::info(format!("Merged {source} into {target}.")), cx);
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
    self.selected_change = None;
    self.all_changes_open = false;
    self.commit_view.update(cx, |view, cx| view.show(root, id, cx));
    cx.notify();
  }

  /// Shows a tab of the branch menu, with an empty filter.
  pub(super) fn set_branch_tab(&mut self, tab: BranchTab, window: &mut Window, cx: &mut Context<Self>) {
    if self.branch_tab == tab {
      return;
    }
    self.branch_tab = tab;
    // Make it clear that the PR filter searches only the rows already loaded.
    self.branch_filter.update(cx, |input, cx| {
      input.set_placeholder(if tab == BranchTab::PullRequests { "Filter loaded pull requests" } else { "Find or create a branch" }, window, cx);
      input.set_value("", window, cx);
    });
    if tab == BranchTab::PullRequests {
      self.load_pull_requests(false, cx);
    }
    cx.notify();
  }

  /// Reads the open pull requests of the repository off the interface thread. What was read a minute ago is used again; `fresh` (the
  /// Refresh button) asks the service, which costs nothing against its limit when nothing changed.
  pub(super) fn load_pull_requests(&mut self, fresh: bool, cx: &mut Context<Self>) {
    self.load_pull_request_page(fresh, None, cx);
  }

  /// Load the current continuation without clearing the filter or existing rows.
  pub(super) fn load_more_pull_requests(&mut self, cx: &mut Context<Self>) {
    if let PullRequests::Loaded(listing) = &self.pull_requests {
      if let Some(next) = listing.next.clone().filter(|_| self.pr_task.is_none()) {
        self.load_pull_request_page(false, Some(next), cx);
      }
    }
  }

  /// Request the first or a subsequent page on the background executor.
  fn load_pull_request_page(&mut self, fresh: bool, cursor: Option<ws_hosting::PageCursor>, cx: &mut Context<Self>) {
    let (Some((url, _)), Some(root)) = (self.hosted_remote(cx), self.projects.active.clone()) else { return };
    let accounts = self.settings.read(cx).accounts.clone();
    // Only a first-page request replaces the visible list with a loading indicator.
    let more = cursor.is_some();
    if !more {
      self.pull_requests = PullRequests::Loading;
    }
    self.pr_epoch += 1;
    let epoch = self.pr_epoch;
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Git accounts.")?;
      if fresh {
        connection.expire();
      }
      ws_hosting::pull_request_page(&connection, &repository, cursor.as_ref())
    });
    self.pr_task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.pr_epoch == epoch && this.projects.active.as_ref() == Some(&root) {
          this.pr_task = None;
          // Keep loaded rows and the continuation available for retry if a later page fails.
          match (&mut this.pull_requests, result) {
            (PullRequests::Loaded(listing), Ok(page)) if more => listing.append(page, |item| &item.number),
            (PullRequests::Loaded(listing), Err(message)) if more => listing.error = Some(message.to_string().into()),
            (_, Ok(page)) => this.pull_requests = PullRequests::Loaded(page.into()),
            (_, Err(message)) => this.pull_requests = PullRequests::Failed(message.to_string().into()),
          }
          cx.notify();
        }
      });
    }));
  }

  /// Opens the dialog that creates a pull request for the current branch.
  pub(super) fn open_pull_request_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    cx.notify();
    let (Some(root), Some(git), Some((url, _))) = (self.projects.active.clone(), self.git.as_ref(), self.hosted_remote(cx)) else { return };
    let Some(sync) = git.sync.as_ref() else { return };
    let target = PullRequestTarget {
      remote_url: url,
      source: git.branch.clone(),
      unpushed: sync.ahead,
      published: sync.upstream,
      suggested_title: ws_git::head_summary(&root).unwrap_or_else(|| git.branch.clone()),
    };
    let accounts = self.settings.read(cx).accounts.clone();
    let form = cx.new(|cx| PullRequestForm::new(accounts, target, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, |this, form, event: &PullRequestEvent, window, cx| match event {
      PullRequestEvent::Opened(opened) => {
        window.close_dialog(cx);
        window.push_notification(Notification::info(format!("Opened pull request #{}: {}", opened.number, opened.title)), cx);
        cx.open_url(&opened.url);
        this.load_pull_requests(false, cx);
      }
      PullRequestEvent::Refused => {
        let url = form.read(cx).remote_url().to_string();
        this.flag_account_issue(&url, IssueKind::PullRequests, cx);
      }
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("Create a pull request").p_5().child(form.clone()));
  }

  /// Opens or closes the branch menu; opening reads the local branches and clears the filter.
  pub(super) fn set_branch_menu(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = open;
    if open {
      self.branch_tab = BranchTab::Branches;
      if let Some(root) = &self.projects.active {
        self.branches = self.listed_branches(root, cx);
      }
      // Reopening always returns to the branch tab and its search prompt.
      self.branch_filter.update(cx, |input, cx| {
        input.set_placeholder("Find or create a branch", window, cx);
        input.set_value("", window, cx);
      });
      // The filter takes the keyboard, as the project menu's does; its field is made on the next frame.
      let filter = self.branch_filter.clone();
      window.defer(cx, move |window, cx| filter.read(cx).focus_handle(cx).focus(window, cx));
    }
    cx.notify();
  }

  /// Asks for a name, creates a branch at the current commit and switches to it. Uncommitted changes come along.
  pub(super) fn new_branch(&mut self, initial: String, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    let Some(current) = self.git.as_ref().map(|git| git.branch.clone()) else { return };
    let default = self.branches.iter().find(|entry| entry.default && entry.remote.is_none()).map(|entry| entry.name.clone());
    let about_default = match default {
      Some(default) if default == current => format!(" {default} is the default branch for your repository."),
      Some(default) => format!(" The default branch of your repository is {default}."),
      None => String::new(),
    };
    let text = SharedString::from(format!("Your new branch will be based on your currently checked out branch ({current}).{about_default}"));
    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
    // Keep the checkbox state across dialog rebuilds and share it between Enter and the submit button.
    let favorite = Rc::new(Cell::new(false));
    let enter_favorite = favorite.clone();
    self._dialog_subscription = Some(cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
      if let InputEvent::PressEnter { .. } = event {
        let name = input.read(cx).value().to_string();
        this.create_branch_asking(name, enter_favorite.get(), window, cx);
      }
    }));
    let workspace = cx.entity();
    let field = input.clone();
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, cx| {
      let (create, name) = (workspace.clone(), field.clone());
      // The checkbox updates the same state the submit button reads.
      let (toggle_favorite, submit_favorite) = (favorite.clone(), favorite.clone());
      dialog
        .centered_modal()
        .title("Create a Branch")
        .p_5()
        .child(
          v_flex()
            .gap_2()
            .child(Label::new("Name").font_weight(FontWeight::SEMIBOLD))
            .child(crate::components::soft_input(&field, cx))
            .child(Label::new(text.clone()).text_size(FONT_SIZE_SM).text_color(muted))
            .child(Checkbox::new("new-branch-favorite").label("Add to favorites").checked(favorite.get()).on_click(move |checked, window, _| {
              toggle_favorite.set(*checked);
              window.refresh();
            })),
        )
        .footer(
          h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("new-branch-cancel").outline().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("new-branch-create").primary().label("Create Branch").on_click(move |_, window, cx| {
              let name = name.read(cx).value().to_string();
              create.update(cx, |this, cx| this.create_branch_asking(name, submit_favorite.get(), window, cx));
            })),
        )
    });
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Reads what one project holds off the interface thread, so its row stops showing what it held before a push, pull or fetch ended
  /// while another project was open.
  pub(super) fn refresh_status_of(&mut self, root: PathBuf, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::quick_status(&root) }
    });
    cx.spawn(async move |this, cx| {
      let found = work.await.map(|(changed, push)| ProjectStatus { changed, push });
      let _ = this.update(cx, |this, cx| {
        if job_scope::remember_status(&mut this.project_status, &root, found) {
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Reads what every open project holds (changed files, commits to push, the branch) off the interface thread.
  pub(super) fn load_project_status(&mut self, cx: &mut Context<Self>) {
    self.project_status_read = Some(Instant::now());
    // A round over slow repositories can outlast the interval: the next one follows it instead of running beside it.
    if !self.project_status_gate.request(None) {
      return;
    }
    let paths: Vec<PathBuf> = self.open_projects().map(|project| project.path.clone()).collect();
    let work = cx.background_executor().spawn(async move {
      let mut statuses = HashMap::new();
      let mut branches = HashMap::new();
      for path in paths {
        let Some((changed, push)) = ws_git::quick_status(&path) else { continue };
        statuses.insert(path.clone(), ProjectStatus { changed, push });
        if let Some(branch) = ws_git::checked_out_branch(&path) {
          branches.insert(path, branch);
        }
      }
      (statuses, branches)
    });
    cx.spawn(async move |this, cx| {
      let (statuses, branches) = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.project_status_gate.finish().is_some() {
          // The gate stays taken for the follow-up, so it is freed for the request that starts it.
          this.project_status_gate = Default::default();
          this.load_project_status(cx);
        }
        if this.project_status != statuses || this.project_branches != branches {
          (this.project_status, this.project_branches) = (statuses, branches);
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Settles what a background job for `root` changed, once it ended: the open project is read again; when the user moved on to
  /// another one, only what the row of `root` shows is. Returns whether `root` is still the open project, the only case in which the
  /// job may change anything else the window shows.
  pub(super) fn settle_job(&mut self, root: &Path, cx: &mut Context<Self>) -> bool {
    if job_scope::lands_here(self.projects.active.as_deref(), root) {
      // Hide rows while operations such as switching branches replace the working tree.
      self.settling = Some(self.refresh_started + 1);
    }
    self.check_bases(cx);
    self.refresh_job_status(root, cx)
  }

  /// Refresh the job's project in the background while keeping the current changes list visible.
  pub(super) fn refresh_job_status(&mut self, root: &Path, cx: &mut Context<Self>) -> bool {
    let here = job_scope::lands_here(self.projects.active.as_deref(), root);
    if here {
      self.refresh_with_explorer_reveal(None, cx);
      cx.notify();
    } else {
      self.refresh_status_of(root.to_path_buf(), cx);
    }
    here
  }

  /// `message`, naming the project when the job that made it ended in another project than the open one.
  pub(super) fn say_where(&self, root: &Path, message: String) -> String {
    let place = (!job_scope::lands_here(self.projects.active.as_deref(), root))
      .then(|| self.projects.projects.iter().find(|project| project.path == root).map(|project| project.name()))
      .flatten();
    job_scope::name_the_place(&message, place.as_deref())
  }

  /// Empties the commit box of `root` after a commit was made there: the open project's boxes, or the draft put away for another one.
  pub(super) fn clear_commit_draft(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if job_scope::lands_here(self.projects.active.as_deref(), root) {
      self.set_commit_message("", "", window, cx);
      self.selected_change = None;
    } else {
      self.retained.drafts().clear(root);
      if let Some(view) = self.retained.view_mut(root) {
        view.selected_change = None;
      }
    }
  }

  /// The push, pull or fetch that is running for the open project, not for another one.
  pub(super) fn remote_work_here(&self) -> Option<&RemoteWork> {
    self.remote_work.as_ref().filter(|work| job_scope::shown_in(&work.root, self.projects.active.as_deref()))
  }
}
