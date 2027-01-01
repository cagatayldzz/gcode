//! What follows a push from the toolbar: its outcome is told at once, and what is known about the remote is refreshed apart from it,
//! only where the push did not already do that.

use super::git::RemoteDone;
use super::helpers::refusal_kind;
use super::Workspace;
use crate::connections::credentials_for_repository;
use crate::job_scope;
use crate::strings::{tr, trf};
use gpui_kit::{
  component::{notification::Notification, WindowExt as _},
  *,
};
use std::path::{Path, PathBuf};

/// The push whose outcome is being shown.
pub(super) struct FinishedPush {
  /// The project it was made in.
  pub(super) root: PathBuf,
  /// The name and the address of its remote.
  pub(super) remote: String,
  pub(super) url: String,
  /// The branch had no upstream, so this published it.
  pub(super) published_branch: bool,
  /// The commit made right before, which a failed push says was kept.
  pub(super) commit: Option<String>,
}

/// A commit that was just made and is to be pushed.
pub(super) struct CommittedPush {
  /// The project it was made in.
  pub(super) root: PathBuf,
  /// Where it goes.
  pub(super) place: ws_git::PushPlace,
  /// Its id.
  pub(super) commit: String,
  /// Open the pull request form once the remote has it.
  pub(super) open_pull_request: bool,
}

// The outcome of a push and whether the remote information is current.
impl Workspace {
  /// Whether what the open project shows about its remote may be out of date.
  pub(super) fn remote_info_stale(&self) -> bool {
    self.projects.active.as_ref().is_some_and(|root| self.stale_remotes.contains(root))
  }

  /// Records whether what is known about the remote of `root` can be trusted to be current.
  pub(super) fn set_remote_stale(&mut self, root: &Path, stale: bool) {
    if stale {
      self.stale_remotes.insert(root.to_path_buf());
    } else {
      self.stale_remotes.remove(root);
    }
  }

  /// The remote was just reached, so what is shown is current; an older refresh still running is stopped and has no say.
  pub(super) fn remote_is_current(&mut self, root: &Path) {
    if let Some((job, _task)) = self.tracking_refreshes.remove(root) {
      self.jobs.cancel(job);
    }
    self.set_remote_stale(root, false);
  }

  /// Says how a push ended. Success, an unknown result and a failure each read differently, and nothing here pushes again.
  pub(super) fn show_push_outcome(&mut self, push: FinishedPush, outcome: ws_git::PushOutcome, window: &mut Window, cx: &mut Context<Self>) {
    let FinishedPush { root, remote, url, published_branch, commit } = push;
    match outcome {
      ws_git::PushOutcome::Published { refresh } => {
        let message = trf(if published_branch { "gitPublishedToRemote" } else { "gitPushedToRemote" }, &[&remote]);
        window.push_notification(Notification::info(self.say_where(&root, message)), cx);
        match refresh {
          // The tracking reference shows the push, so there is nothing to ask the remote for.
          None => self.remote_is_current(&root),
          Some(destination) => self.refresh_after_push(root, destination, window, cx),
        }
      }
      // What the remote holds is not known until it is fetched, so the counts shown here are not to be relied on.
      ws_git::PushOutcome::Unknown(error) => {
        self.set_remote_stale(&root, true);
        window.push_notification(Notification::warning(self.say_where(&root, trf("gitPushResultUnknown", &[&remote, &error]))), cx);
      }
      ws_git::PushOutcome::Stopped => {
        self.set_remote_stale(&root, true);
        window.push_notification(Notification::info(self.say_where(&root, trf("gitPushStopped", &[&remote]))), cx);
      }
      ws_git::PushOutcome::Failed(message) => {
        if let Some(kind) = refusal_kind(&message) {
          self.flag_account_issue(&url, kind, cx);
        }
        let message = match commit {
          Some(commit) => trf("changesCommittedButFailed", &[&commit, &message]),
          None => message,
        };
        self.push_remote_failure(self.say_where(&root, message), &url, window, cx);
      }
    }
  }

  /// Pushes a commit the same way the toolbar does: with progress and a stop button, and an outcome told apart from any
  /// refresh after it. Nothing is repeated, and the commit is kept whatever happens.
  pub(super) fn push_after_commit(&mut self, push: CommittedPush, window: &mut Window, cx: &mut Context<Self>) {
    let CommittedPush { root, place, commit, open_pull_request } = push;
    let key = if place.upstream { "gitPushingToRemote" } else { "gitPublishingBranch" };
    let title = trf(key, &[&place.remote]);
    let accounts = self.settings.read(cx).accounts.clone();
    let folder = root.clone();
    self.start_remote_job(
      root.clone(),
      title,
      tr("gitPreparingPush"),
      move |report| {
        let credentials = credentials_for_repository(&accounts, &folder);
        RemoteDone::Push(ws_git::publish(&folder, credentials.as_ref(), report))
      },
      move |this, done, window, cx| {
        let RemoteDone::Push(outcome) = done else { return };
        let published = matches!(outcome, ws_git::PushOutcome::Published { .. });
        let finished =
          FinishedPush { root: root.clone(), remote: place.remote, url: place.url, published_branch: !place.upstream, commit: Some(commit) };
        this.show_push_outcome(finished, outcome, window, cx);
        // The form belongs to the project in view, which may have changed while the push ran.
        if published && open_pull_request && job_scope::lands_here(this.projects.active.as_deref(), &root) {
          this.open_pull_request_form(window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Fetches the pushed branch in the background. The push has been reported already: a failure here only marks the remote
  /// information as out of date. Other Git actions stay available meanwhile.
  fn refresh_after_push(&mut self, root: PathBuf, destination: ws_git::Destination, window: &mut Window, cx: &mut Context<Self>) {
    // On the job board, closing the project and quitting stop the fetch.
    let (job, stop) = self.jobs.start(&root.to_string_lossy(), "remote-refresh");
    let cancel = stop.token().clone();
    let accounts = self.settings.read(cx).accounts.clone();
    let remote = destination.remote.clone();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let credentials = credentials_for_repository(&accounts, &root);
        ws_git::with_cancel(&cancel, || ws_git::refresh_destination(&root, &destination, credentials.as_ref()))
      }
    });
    let task = cx.spawn_in(window, {
      let root = root.clone();
      async move |this, cx| {
        let result = work.await;
        let _ = this.update_in(cx, |this, window, cx| {
          // A later push of this project, or closing it, leaves this answer without a say.
          if !this.jobs.finish(job, result.clone()) {
            return;
          }
          this.jobs.prune();
          this.set_remote_stale(&root, result.is_err());
          if let Err(error) = result {
            if !error.starts_with(ws_git::CANCELLED) {
              let message = trf("gitPushedRefreshFailed", &[&remote, &error]);
              window.push_notification(Notification::warning(this.say_where(&root, message)), cx);
            }
          }
          this.refresh_job_status(&root, cx);
          cx.notify();
        });
      }
    });
    // Kept by project: a newer refresh takes the place of the one before it.
    self.tracking_refreshes.insert(root, (job, task));
  }

  /// The note added to the remote button and its menu while the information is out of date.
  pub(super) fn stale_note() -> &'static str {
    tr("gitPanelRemoteStale")
  }
}
