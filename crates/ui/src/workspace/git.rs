//! Git state: remotes, history, comparing, branches and project status.

use super::git_publish::FinishedPush;
use super::helpers::{progress_fraction, refusal_kind};
use super::{IssueKind, ProjectStatus, RemoteWork, Workspace, PROGRESS_INTERVAL, PROJECT_STATUS_INTERVAL, REMOTE_FINISH};
use crate::job_scope::{self};
use crate::strings::{tr, trf};
use crate::{
  components::CenteredModal as _,
  connections::credentials_for_repository,
  pull_request::{PullRequestEvent, PullRequestForm, PullRequestTarget},
  theme::FONT_SIZE_SM,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    notification::Notification,
    v_flex, ActiveTheme, WindowExt as _,
  },
  *,
};
use std::{
  cell::Cell,
  collections::HashMap,
  path::{Path, PathBuf},
  rc::Rc,
  sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
  },
  time::Instant,
};
use ws_hosting::RepoRef;

/// What the one remote job of the toolbar ended with.
pub(super) enum RemoteDone {
  /// A push, whose outcome may also be that nobody knows.
  Push(ws_git::PushOutcome),
  /// A pull or fetch.
  Sync(Result<String, String>),
}

// The job board's view of the end of a remote job.
impl RemoteDone {
  /// Success, or why not; a stop by request is told by its marker.
  fn ended(&self) -> Result<(), String> {
    match self {
      Self::Push(ws_git::PushOutcome::Published { .. }) => Ok(()),
      Self::Push(ws_git::PushOutcome::Stopped) => Err(ws_git::CANCELLED.to_string()),
      Self::Push(ws_git::PushOutcome::Unknown(error) | ws_git::PushOutcome::Failed(error)) => Err(error.clone()),
      Self::Sync(result) => result.as_ref().map(|_| ()).map_err(Clone::clone),
    }
  }
}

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
      (trf("gitAbort", &[&operation.label().to_lowercase()]), tr("gitGitTryReturn"), tr("commonAbort"))
    } else {
      (tr("gitSkipCurrentCommit").into(), tr("gitGitLeaveOutCurrent"), tr("commonSkip"))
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
      window.push_notification(crate::failure(tr("gitSaveAffectedEditor")), cx);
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
            let result = if step == ws_git::OperationStep::Abort { "{} aborted." } else { "{} finished." };
            window.push_notification(Notification::info(this.say_where(&root, trf(result, &[&tr(operation.label())]))), cx);
          }
          Ok(remaining) => {
            window.push_notification(Notification::info(this.say_where(&root, trf("commonStillProgress", &[&tr(remaining.label())]))), cx)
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
      trf("gitPullingFromRemote", &[&remote])
    } else if !sync.upstream {
      tr("gitPublishingBranch").to_string()
    } else if sync.ahead > 0 {
      trf("gitPushingToRemote", &[&remote])
    } else {
      trf("gitFetchingRemote", &[&remote])
    };
    let pushing = sync.behind == 0 && (sync.ahead > 0 || !sync.upstream);
    // Only a plain fetch says by itself whether the remote could be read; a pull can fail after reading it.
    let fetching = !pushing && sync.behind == 0;
    let published_branch = !sync.upstream;
    let first = if pushing { tr("gitPreparingPush") } else { tr("commonConnecting") };
    let accounts = self.settings.read(cx).accounts.clone();
    let folder = root.clone();
    // Use the cached branch status to choose the operation shown in the toolbar.
    let work = move |report: &dyn Fn(&str)| {
      let credentials = credentials_for_repository(&accounts, &folder);
      if pushing {
        // A push ends with its own outcome: what follows it cannot turn it into a failure.
        return RemoteDone::Push(ws_git::publish(&folder, credentials.as_ref(), report));
      }
      RemoteDone::Sync(if sync.behind == 0 {
        ws_git::fetch(&folder, credentials.as_ref(), report)
      } else if stash {
        ws_git::pull_over_local_changes(&folder, credentials.as_ref(), report)
      } else {
        ws_git::pull(&folder, credentials.as_ref(), report)
      })
    };
    let job_root = root.clone();
    let done = move |this: &mut Self, result: RemoteDone, window: &mut Window, cx: &mut Context<Self>| {
      let result = match result {
        RemoteDone::Push(outcome) => {
          let push = FinishedPush { root: root.clone(), remote, url: remote_url, published_branch, commit: None };
          this.show_push_outcome(push, outcome, window, cx);
          return;
        }
        RemoteDone::Sync(result) => result,
      };
      match result {
        Ok(_) => this.remote_is_current(&root),
        // The user asked for this, so it is not a failure. A stopped pull may still report what it left behind.
        Err(message) if message.starts_with(ws_git::CANCELLED) => {
          window.push_notification(Notification::info(this.say_where(&root, message)), cx);
        }
        Err(message) => {
          if fetching {
            this.set_remote_stale(&root, true);
          }
          if let Some(kind) = refusal_kind(&message) {
            this.flag_account_issue(&remote_url, kind, cx);
          }
          this.push_remote_failure(this.say_where(&root, message), &remote_url, window, cx)
        }
      }
    };
    self.start_remote_job(job_root, title, first, work, done, window, cx);
  }

  /// Runs one remote operation of `root` in the background with its progress, stop button and closing fill, then hands what it
  /// ended with to `done`. The toolbar shows one such job at a time: while one is shown, another one (a push after a commit
  /// made meanwhile) runs quietly beside it and only tells how it ended.
  #[allow(clippy::too_many_arguments)]
  pub(super) fn start_remote_job(
    &mut self,
    root: PathBuf,
    title: String,
    first: &'static str,
    work: impl FnOnce(&dyn Fn(&str)) -> RemoteDone + Send + 'static,
    done: impl FnOnce(&mut Self, RemoteDone, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    // The start is told in a notification at the top right, not in the Git panel.
    window.push_notification(Notification::info(format!("{title}…")), cx);
    if self.remote_work.is_some() {
      let work = cx.background_executor().spawn(async move { work(&|_: &str| {}) });
      cx.spawn_in(window, async move |this, cx| {
        let result = work.await;
        let _ = this.update_in(cx, |this, window, cx| {
          this.settle_job(&root, cx);
          this.check_merged(false, cx);
          done(this, result, window, cx);
          cx.notify();
        });
      })
      .detach();
      return;
    }
    let progress = Arc::new(Mutex::new(String::from(first)));
    let fraction = Arc::new(AtomicU32::new(0));
    // The board owns the request to stop: the button, closing the project and quitting all end the `git` programs through it.
    let (job, stop) = self.jobs.start(&root.to_string_lossy(), "remote-sync");
    let cancel = stop.token().clone();
    self.remote_work = Some(RemoteWork {
      job,
      cancel: cancel.clone(),
      root: root.clone(),
      progress: progress.clone(),
      fraction: fraction.clone(),
      started: std::time::Instant::now(),
    });
    cx.notify();
    let work = cx.background_executor().spawn({
      // The fill follows the percentages of the one `git` command that runs.
      let report = move |line: &str| {
        *progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = line.to_string();
        let done = progress_fraction(line).unwrap_or(0.);
        fraction.fetch_max((done * 1000.) as u32, Ordering::Relaxed);
      };
      // Every `git` program of the job can be cancelled.
      async move { ws_git::with_cancel(&cancel, || work(&report)) }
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
          this.jobs.finish(work.job, result.ended());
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
        done(this, result, window, cx);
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

  /// Opens the dialog that creates a pull request for the current branch.
  pub(super) fn open_pull_request_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    cx.notify();
    let (Some(root), Some(git), Some((url, _))) = (self.projects.active.clone(), self.git.as_ref(), self.hosted_remote(cx)) else { return };
    let Some(sync) = git.sync.as_ref() else { return };
    let conversations = self
      .chats
      .iter()
      .filter_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let on_branch = conversation.project == root && conversation.open_branch().is_some_and(|branch| branch.name == git.branch);
        on_branch.then(|| conversation.items.to_vec())
      })
      .collect();
    let target = PullRequestTarget {
      conversations,
      remote_url: url,
      source: git.branch.clone(),
      unpushed: sync.ahead,
      published: sync.upstream,
      suggested_title: ws_git::head_summary(&root).unwrap_or_else(|| git.branch.clone()),
      suggested_description: String::new(),
      base: None,
      work_item: None,
    };
    self.open_pull_request_dialog(target, |_, opened, _, cx| cx.open_url(&opened.url), window, cx);
  }

  /// Shows the form that confirms a pull request; `opened` runs once the service has opened it.
  pub(super) fn open_pull_request_dialog(
    &mut self,
    target: PullRequestTarget,
    opened: impl Fn(&mut Self, &ws_hosting::PullRequest, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let accounts = self.settings.read(cx).accounts.clone();
    let form = cx.new(|cx| PullRequestForm::new(accounts, target, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&form, window, move |this, form, event: &PullRequestEvent, window, cx| match event {
      PullRequestEvent::Opened(request) => {
        window.close_dialog(cx);
        window.push_notification(Notification::info(trf("gitOpenedPullRequest", &[&request.number, &request.title])), cx);
        opened(this, request, window, cx);
      }
      PullRequestEvent::Refused => {
        let url = form.read(cx).remote_url().to_string();
        this.flag_account_issue(&url, IssueKind::PullRequests, cx);
      }
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("commonCreatePull")).p_5().child(form.clone()));
  }

  /// Opens or closes the branch menu; opening reads the local branches again and clears the filter.
  pub(super) fn set_branch_menu(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
    // A menu closed over a new conversation gives the keyboard back to its message box.
    if !open && self.branch_menu_at_composer && self.composer.is_some() {
      let input = self.composer_input.clone();
      window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    }
    // It hangs from the Git bar's button unless the composer says otherwise right after.
    self.branch_menu_at_composer = false;
    self.branch_menu_open = open;
    if open {
      // The list read last is shown at once; a newer one replaces it from the background.
      self.reload_branches(cx);
      // Reopening starts from an empty search with its prompt.
      self.branch_filter.update(cx, |input, cx| {
        input.set_placeholder(tr("commonFindOrCreate"), window, cx);
        input.set_value("", window, cx);
      });
      // The filter takes the keyboard, as the project menu's does; its field is made on the next frame.
      let filter = self.branch_filter.clone();
      window.defer(cx, move |window, cx| filter.read(cx).focus_handle(cx).focus(window, cx));
    }
    cx.notify();
  }

  /// Opens the branch menu from under a new conversation's message box. The menu and its actions work on the open project, so
  /// the composer's project is opened first when it is another one; the message being written stays.
  pub(super) fn open_composer_branch_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(project) = self.composer.as_ref().map(|composer| composer.project.clone()) else { return };
    // A switch to the main branch that is still being prepared must not undo the branch picked here.
    self.main_branch_task = None;
    if self.projects.active.as_ref() != Some(&project) {
      self.select_project_keeping_view(project, window, cx);
    }
    self.set_branch_menu(true, window, cx);
    self.branch_menu_at_composer = true;
  }

  /// Asks for a name, creates a branch at the current commit and switches to it. Uncommitted changes come along.
  pub(super) fn new_branch(&mut self, initial: String, window: &mut Window, cx: &mut Context<Self>) {
    self.branch_menu_open = false;
    let Some(current) = self.git.as_ref().map(|git| git.branch.clone()) else { return };
    let default = self.branches.iter().find(|entry| entry.default && entry.remote.is_none()).map(|entry| entry.name.clone());
    let about_default = match default {
      Some(default) if default == current => trf("gitDefaultDefault", &[&default]),
      Some(default) => trf("gitDefaultBranch", &[&default]),
      None => String::new(),
    };
    let text = SharedString::from(trf("gitNewBranchBased", &[&current, &about_default]));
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
        .title(tr("commonCreateBranch"))
        .p_5()
        .child(
          v_flex()
            .gap_2()
            .child(Label::new(tr("commonName")).font_weight(FontWeight::SEMIBOLD))
            .child(crate::components::soft_input(&field, cx))
            .child(Label::new(text.clone()).text_size(FONT_SIZE_SM).text_color(muted))
            .child(Checkbox::new("new-branch-favorite").label(tr("commonAddToFavorites")).checked(favorite.get()).on_click(
              move |checked, window, _| {
                toggle_favorite.set(*checked);
                window.refresh();
              },
            )),
        )
        .footer(
          h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("new-branch-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("new-branch-create").primary().label(tr("commonCreateBranch")).on_click(move |_, window, cx| {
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

  /// Reads the projects' badges again when the last round is old.
  pub(super) fn load_project_status_if_due(&mut self, cx: &mut Context<Self>) {
    if self.project_status_read.is_none_or(|read| read.elapsed() >= PROJECT_STATUS_INTERVAL) {
      self.load_project_status(cx);
    }
  }

  /// Reads what every open project holds (changed files, commits to push, the branch) off the interface thread.
  pub(super) fn load_project_status(&mut self, cx: &mut Context<Self>) {
    self.project_status_read = Some(Instant::now());
    // A round over slow repositories can outlast the interval: the next one follows it instead of running beside it.
    if !self.project_status_gate.request(None) {
      return;
    }
    // The open project is not walked a second time: its badge says what the window itself shows. The branch alone is read, which
    // costs next to nothing. Projects that were slow to read and are not due yet keep what is known about them.
    let now = Instant::now();
    let shown = self.projects.active.clone().zip(self.git.as_ref().map(|git| git.is_known().then(|| git.status())));
    let held: Vec<PathBuf> = self.badge_holds.iter().filter(|(_, until)| **until > now).map(|(path, _)| path.clone()).collect();
    let paths: Vec<PathBuf> = self.open_projects().map(|project| project.path.clone()).collect();
    let work = cx.background_executor().spawn({
      let held = held.clone();
      async move {
        let mut statuses = HashMap::new();
        let mut branches = HashMap::new();
        let mut holds = Vec::new();
        for path in paths {
          if held.contains(&path) {
            continue;
          }
          let status = match &shown {
            Some((active, status)) if *active == path => *status,
            _ => {
              let started = Instant::now();
              let status = ws_git::quick_status(&path);
              holds.extend(crate::refresh_gate::badge_hold(started.elapsed(), PROJECT_STATUS_INTERVAL).map(|hold| (path.clone(), started + hold)));
              status
            }
          };
          // A state that could not be read gets no badge, never a clean one.
          let Some((changed, push)) = status else { continue };
          statuses.insert(path.clone(), ProjectStatus { changed, push });
          if let Some(branch) = ws_git::checked_out_branch(&path) {
            branches.insert(path, branch);
          }
        }
        (statuses, branches, holds)
      }
    });
    cx.spawn(async move |this, cx| {
      let (mut statuses, mut branches, holds) = work.await;
      let _ = this.update(cx, |this, cx| {
        for path in held {
          statuses.extend(this.project_status.get(&path).map(|status| (path.clone(), *status)));
          branches.extend(this.project_branches.get(&path).map(|branch| (path.clone(), branch.clone())));
        }
        this.badge_holds.retain(|_, until| *until > Instant::now());
        this.badge_holds.extend(holds);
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
