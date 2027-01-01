//! Commenting on and closing the issues a conversation solved, once a push brought the work to the default branch. The app asks
//! the hosting service itself, so no assistant or model is involved and no tokens are spent.

use super::issue_stages::{outcome_of, IssueHold};
use super::work_branches::repository_of;
use super::*;
use crate::chat::Chat;
use crate::inbox::data::Signed;
use crate::strings::{tr, trf};
use std::time::{Duration, Instant};
use ws_conversation::{IssueOutcome, IssueStage};

/// One conversation whose solved issues wait for a push.
pub(super) struct PushLook {
  chat: EntityId,
  folder: PathBuf,
  delivered: Option<String>,
  files: Vec<PathBuf>,
  /// The work had a branch or a delivery, so only that commit on the default branch shows that it got there.
  needs_delivery: bool,
  seen: Option<String>,
}

/// Where the default branch stands for one conversation, with the commit its work is there with after a push.
pub(super) struct Looked {
  chat: EntityId,
  tip: String,
  commit: Option<String>,
}

// The look itself reads the repository, off the interface thread.
impl PushLook {
  /// Reads the default branch of `origin`. The first look only notes it, so that nothing is closed by opening the app.
  pub(super) fn run(self) -> Option<Looked> {
    let (_, tip) = ws_git::remote_default_tip(&self.folder)?;
    let pushed = self.seen.as_ref().is_some_and(|seen| *seen != tip);
    let commit = pushed.then(|| ws_git::pushed_work(&self.folder, self.delivered.as_deref(), &self.files, self.needs_delivery)).flatten();
    Some(Looked { chat: self.chat, tip, commit })
  }
}

/// The comment on an issue solved in a conversation. It is read by others, so it holds only what the commit itself says.
fn solved_comment(folder: &Path, commit: &str) -> String {
  let subject = ws_git::commit_detail(folder, commit).map(|detail| format!("\n\n> {}", detail.info.summary)).unwrap_or_default();
  format!("Verified as resolved in commit {commit}.{subject}")
}

/// The folder to read the repository of a conversation from: its own, or the project's once that is gone.
fn folder_of(conversation: &ws_conversation::Conversation) -> PathBuf {
  if conversation.folder.is_dir() {
    conversation.folder.clone()
  } else {
    conversation.project.clone()
  }
}

// Noticing pushes, reporting what is due and the user's own request.
impl Workspace {
  /// The conversations to look at for a push. Reports left due, as by quitting in the middle, are taken up here too.
  pub(super) fn push_looks(&mut self, cx: &mut Context<Self>) -> Vec<PushLook> {
    let mut looks = Vec::new();
    for chat in self.chats.clone() {
      chat.update(cx, |chat, cx| {
        if !chat.conversation.solved.due().is_empty() && !self.issue_jobs.contains_key(&chat.conversation.id) {
          cx.notify();
        }
        if !chat.conversation.settled_work() {
          return;
        }
        let numbers = chat.solved_numbers();
        let conversation = &chat.conversation;
        if conversation.unreported_issues(&numbers).is_empty() {
          return;
        }
        looks.push(PushLook {
          chat: cx.entity_id(),
          folder: folder_of(conversation),
          delivered: conversation.delivered.clone(),
          files: conversation.loose_files(),
          needs_delivery: conversation.delivered.is_some() || conversation.branch.is_some(),
          seen: conversation.solved.seen.clone(),
        });
      });
    }
    looks
  }

  /// Takes in what the looks found.
  pub(super) fn take_push_looks(&mut self, looked: Vec<Option<Looked>>, cx: &mut Context<Self>) {
    for Looked { chat, tip, commit } in looked.into_iter().flatten() {
      if let Some(chat) = self.chats.iter().find(|found| found.entity_id() == chat).cloned() {
        // Another turn may have begun while the repository was read.
        chat.update(cx, |chat, cx| {
          if chat.conversation.settled_work() {
            chat.note_push_look(tip, commit, cx);
          }
        });
      }
    }
  }

  /// Shows an issue's page in a tab of the browser.
  pub(super) fn open_solved_issue(&mut self, chat: &Entity<Chat>, number: u64, window: &mut Window, cx: &mut Context<Self>) {
    let folder = folder_of(&chat.read(cx).conversation);
    let accounts = self.settings.read(cx).accounts.items.clone();
    // The remote is read from the repository, off the interface thread.
    let work = cx.background_executor().spawn(async move {
      let repository = ws_hosting::web_repository(&ws_git::remote_url(&folder)?, &accounts)?;
      Some(ws_hosting::issue_page(&repository, number))
    });
    cx.spawn_in(window, async move |this, cx| {
      let page = work.await;
      let _ = this.update_in(cx, |this, window, cx| match page {
        Some(page) => this.open_browser(page, window, cx),
        None => window.push_notification(crate::failure(tr("commonProjectNoRemote")), cx),
      });
    })
    .detach();
  }

  /// The user asked to close them. It still takes the work to be on the default branch of `origin`.
  pub(super) fn close_solved_issues(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    if conversation.working || conversation.pushing || conversation.open_branch().is_some() {
      self.tell_chat(&id, gpui_kit::component::notification::NotificationType::Info, tr("solvedIssuesNotPushed").to_string(), window, cx);
      return;
    }
    let (folder, delivered, files) = (folder_of(conversation), conversation.delivered.clone(), conversation.loose_files());
    let work = cx.background_executor().spawn(async move { ws_git::pushed_work(&folder, delivered.as_deref(), &files, false) });
    cx.spawn_in(window, async move |this, cx| {
      let commit = work.await;
      let _ = this.update_in(cx, |this, window, cx| match commit {
        Some(commit) => chat.update(cx, |chat, cx| chat.arm_solved_issues(&commit, true, cx)),
        None => this.tell_chat(&id, gpui_kit::component::notification::NotificationType::Info, tr("solvedIssuesNotPushed").to_string(), window, cx),
      });
    })
    .detach();
  }

  /// Reports the issues that are due; `false` when none is. It shares the jobs of the issue stages, so that one conversation
  /// never asks the service twice at once.
  pub(super) fn report_solved_issues(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let conversation = &chat.read(cx).conversation;
    let due = conversation.solved.due();
    if due.is_empty() {
      return false;
    }
    let (id, project) = (conversation.id.clone(), conversation.project.clone());
    let settings = self.settings.read(cx);
    let (accounts, comments) = (settings.accounts.clone(), settings.preferences.comment_on_issues);
    let work = cx.background_executor().spawn(async move {
      let signed = repository_of(&accounts, &project).map(|(connection, repository)| Signed { connection, repository });
      let reports = due.into_iter().map(|(issue, commit)| {
        let result = signed.as_ref().map_err(Clone::clone).and_then(|signed| {
          let Some(tracker) = signed.tracker() else { return Err(tr("branchesNoConnected").to_string()) };
          Ok((tracker, signed))
        });
        // What did not get through is told apart from what was refused: only the former is asked again by itself.
        let result = result.map_err(|error| (error, None)).and_then(|(tracker, signed)| {
          let body = comments.then(|| solved_comment(&project, &commit));
          // The tracker does not say what kind of failure it was, so it gets the bounded retries.
          ws_tracker::deliver(&tracker, issue, body.as_deref().map(|body| (body, commit.as_str())), false).map_err(|error| (error, Some(None)))?;
          ws_hosting::set_issue_status(&signed.connection, &signed.repository, issue, ws_hosting::IssueStatus::Done).map_err(|error| {
            let wait = match outcome_of(&error) {
              IssueOutcome::Unreached(wait) => Some(wait),
              _ => None,
            };
            (error.to_string(), wait)
          })
        });
        (issue, commit, result.err())
      });
      reports.collect::<Vec<_>>()
    });
    let (key, chat) = (id.clone(), chat.clone());
    let job = cx.spawn_in(window, async move |this, cx| {
      let reports = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.issue_jobs.remove(&key);
        // The longest wait the service asked for, if any report did not get through.
        let mut unreached = None;
        let mut failures = Vec::new();
        for (issue, commit, error) in reports {
          match error {
            None => chat.update(cx, |chat, cx| chat.record_issue_report(issue, commit, None, cx)),
            Some((error, Some(wait))) => {
              unreached = unreached.max(Some(wait));
              failures.push(trf("issueStagesNotClosed", &[&issue, &error]));
              chat.update(cx, |chat, cx| chat.record_unreached_report(issue, commit, error, cx));
            }
            Some((error, None)) => {
              window.push_notification(crate::failure(trf("issueStagesNotClosed", &[&issue, &error])), cx);
              chat.update(cx, |chat, cx| chat.record_issue_report(issue, commit, Some(error), cx));
            }
          }
        }
        match unreached {
          Some(wait) => this.schedule_report_retry(&chat, wait, failures, window, cx),
          None => {
            this.report_holds.remove(&key);
          }
        }
        // A stage of the issue it was started from may have waited for this.
        this.report_issue_stage(chat, window, cx);
      });
    });
    self.issue_jobs.insert(id, job);
    true
  }

  /// Schedules the next try of reports that did not get through, with the same bounded waits as the issue stages. Only the
  /// first failure of a run is told.
  fn schedule_report_retry(
    &mut self,
    chat: &Entity<Chat>,
    wait: Option<Duration>,
    failures: Vec<String>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let id = chat.read(cx).conversation.id.clone();
    let mut retry = self.report_holds.get(&id).map(|hold| hold.retry).unwrap_or_default();
    let next = retry.failed(IssueStage::Done, IssueOutcome::Unreached(wait));
    // The timer belongs to the entry, so that forgetting the entry cancels it.
    let timer = next.retry_in.map(|wait| {
      let (chat, id) = (chat.downgrade(), id.clone());
      cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update_in(cx, |this, window, cx| {
          let Some(hold) = this.report_holds.get_mut(&id) else { return };
          hold.retry.release();
          if let Some(chat) = chat.upgrade() {
            this.retry_reports(chat, false, window, cx);
          }
        });
      })
    });
    self.report_holds.insert(id, IssueHold { retry, failed_at: Instant::now(), _timer: timer });
    if next.tell {
      for message in failures {
        window.push_notification(crate::failure(message), cx);
      }
    }
  }

  /// Makes the failed reports of one conversation due and sends them.
  pub(super) fn retry_reports(&mut self, chat: Entity<Chat>, refused: bool, window: &mut Window, cx: &mut Context<Self>) {
    chat.update(cx, |chat, cx| chat.retry_failed_reports(refused, cx));
    self.report_issue_stage(chat, window, cx);
  }
}
