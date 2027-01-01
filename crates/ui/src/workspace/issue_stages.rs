//! Keeps the issue a conversation was started from in step with its work: in progress while it is worked on, in review once its
//! pull request is open, and closed once a commit brought the work to the base. A move counts once the service confirmed it; one
//! that did not get through is retried a few times, and again when the account is connected anew, the user asks or the app starts.

use super::*;
use crate::chat::Chat;
use crate::inbox::data::Signed;
use crate::strings::{tr, trf};
use gpui_kit::component::notification::Notification;
use std::time::{Duration, Instant};
use ws_conversation::{IssueOutcome, IssueRetry, IssueStage};

/// How soon after a failure coming back to the window may try again, once the automatic retries are used up.
const WAKE_AFTER: Duration = Duration::from_secs(60);

/// Identifies the notification of a move that failed, so that a later one takes its place.
struct IssueMoveFailure;

/// The retries of one conversation's move, with the timer of the scheduled one.
pub(super) struct IssueHold {
  pub(super) retry: IssueRetry,
  pub(super) failed_at: Instant,
  pub(super) _timer: Option<Task<()>>,
}

/// The comment on a closed issue. It is read by others, so it is English and holds only what the commit itself says.
fn delivery_comment(folder: &Path, commit: &str, pull_request: Option<u64>) -> String {
  let request = pull_request.map(|number| format!(" through #{number}")).unwrap_or_default();
  let subject = ws_git::commit_detail(folder, commit).map(|detail| format!("\n\n> {}", detail.info.summary)).unwrap_or_default();
  format!("Done in commit {commit}{request}.{subject}")
}

/// What a move of an issue did: the report of a closed one, what became of the move, and why it failed.
struct Moved {
  /// The issue that was to be closed, with its commit and why that failed.
  report: Option<(u64, String, Option<String>)>,
  outcome: IssueOutcome,
  /// The issue and what to tell about it, when the move failed.
  failure: Option<(u64, String)>,
}

/// Whether a failed request is worth making again by itself.
pub(super) fn outcome_of(error: &ws_hosting::HostingError) -> IssueOutcome {
  use ws_hosting::ErrorKind;
  match error.kind {
    ErrorKind::Auth | ErrorKind::Permission | ErrorKind::NotFound | ErrorKind::Invalid => IssueOutcome::Refused,
    ErrorKind::RateLimited(wait) => IssueOutcome::Unreached(Some(wait)),
    ErrorKind::Network | ErrorKind::Other => IssueOutcome::Unreached(None),
  }
}

impl Workspace {
  /// Moves the issue of a conversation when its work has reached another stage. Called on every change of the conversation, so
  /// everything before the background work is cheap.
  pub(super) fn report_issue_stage(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    // An answer to the question whether the pushed base resolves the issue is read first; it may finish the issue right here.
    if chat.update(cx, |chat, cx| chat.read_issue_answer(cx)) {
      self.check_bases(cx);
    }
    // The latest stage is noted even while a request is on its way, so that it survives a restart.
    if let Some(stage) = chat.read(cx).conversation.next_issue_stage() {
      chat.update(cx, |chat, cx| chat.want_issue_stage(stage, cx));
    }
    let id = chat.read(cx).conversation.id.clone();
    // One request at a time, so that a slow one cannot arrive after the next; its end looks again.
    if self.issue_jobs.contains_key(&id) || self.report_solved_issues(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(stage) = conversation.pending_issue_stage() else {
      self.issue_holds.remove(&id);
      return;
    };
    // A failed one waits for its retry rather than being asked again on every change.
    if self.issue_holds.get(&id).is_some_and(|hold| !hold.retry.may_send(stage)) {
      return;
    }
    let Some(number) = conversation.named_issue() else { return };
    // The project's folder stands in for a worktree that is gone.
    let folder = if conversation.folder.is_dir() { conversation.folder.clone() } else { conversation.project.clone() };
    // Only the first message says which issue it was started from.
    let items = conversation.items.opening().to_vec();
    let pull_request = conversation.branch.as_ref().and_then(|branch| branch.pull_request);
    let delivered = conversation.delivered.clone();
    let verified = conversation.issue_check.resolved.clone();
    let settings = self.settings.read(cx);
    let (accounts, comments) = (settings.accounts.clone(), settings.preferences.comment_on_issues);
    let work = cx.background_executor().spawn(async move {
      let mut report = None;
      let mut failure = None;
      let outcome = (|| -> IssueOutcome {
        let status = match stage {
          IssueStage::InProgress => ws_hosting::IssueStatus::InProgress,
          IssueStage::InReview => ws_hosting::IssueStatus::InReview,
          IssueStage::Done => ws_hosting::IssueStatus::Done,
        };
        // A folder without a remote has no issue to move.
        let Some(url) = ws_git::remote_url(&folder) else { return IssueOutcome::NotApplicable };
        let Some((connection, repository)) = accounts.for_remote(&url, &accounts.keychain()) else {
          failure = Some((number, trf("issueStagesNoAccount", &[&number, &status.name()])));
          return IssueOutcome::NoAccount;
        };
        let name = format!("{}/{}", repository.namespace, repository.name);
        let Some(issue) = ws_conversation::linked_issue(&items, &name) else { return IssueOutcome::NotApplicable };
        // Only GitHub has stages short of closed.
        if stage != IssueStage::Done && connection.account.provider != ws_hosting::Provider::GitHub {
          return IssueOutcome::NotApplicable;
        }
        let mut failed = |error: ws_hosting::HostingError| {
          failure = Some((issue, trf("issueStagesNotMoved", &[&issue, &status.name(), &error.user_message()])));
          outcome_of(&error)
        };
        // A branch removed on the remote also finishes a conversation, though its request may have been closed unmerged.
        if let Some(number) = pull_request.filter(|_| stage == IssueStage::Done && verified.is_none()) {
          match ws_hosting::pull_request_merged(&connection, &repository, number) {
            Ok(true) => {}
            Ok(false) => return IssueOutcome::Unmerged,
            Err(error) => return failed(error),
          }
        }
        if stage != IssueStage::Done {
          return match ws_hosting::set_issue_status(&connection, &repository, issue, status) {
            Ok(()) => IssueOutcome::Moved,
            Err(error) => failed(error),
          };
        }
        // Without a delivery by the app, the comment says what was checked rather than which commit did the work.
        let commit = delivered.clone().or_else(|| verified.clone()).unwrap_or_default();
        let comment = match delivered {
          Some(commit) => Some(delivery_comment(&folder, &commit, pull_request)),
          None => verified.map(|commit| format!("Verified as resolved in commit {commit}.")),
        };
        let comment = comment.filter(|_| comments);
        let signed = Signed { connection, repository };
        // Asked for by itself: the status below changes nothing in a repository without issue statuses.
        let Some(tracker) = signed.tracker() else { return IssueOutcome::NotApplicable };
        let closed = ws_tracker::deliver(&tracker, issue, comment.as_deref().map(|body| (body, commit.as_str())), true);
        report = Some((issue, commit, closed.as_ref().err().map(|error| trf("issueStagesNotClosed", &[&issue, error]))));
        // The tracker does not say what kind of failure it was, so it gets the bounded retries.
        if let Err(error) = closed {
          failure = Some((issue, trf("issueStagesNotClosed", &[&issue, &error])));
          return IssueOutcome::Unreached(None);
        }
        match ws_hosting::set_issue_status(&signed.connection, &signed.repository, issue, status) {
          Ok(()) => IssueOutcome::Moved,
          Err(error) => failed(error),
        }
      })();
      Moved { report, outcome, failure }
    });
    let key = id.clone();
    let job = cx.spawn_in(window, async move |this, cx| {
      let moved = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.issue_jobs.remove(&key);
        // The retry is settled before the conversation changes, which looks at it again.
        this.settle_issue_move(&chat, stage, moved.outcome, moved.failure, window, cx);
        // Kept with the conversation, where a failed one can be tried again.
        if let Some((issue, commit, error)) = moved.report {
          chat.update(cx, |chat, cx| chat.record_issue_report(issue, commit, error, cx));
        }
        chat.update(cx, |chat, cx| chat.answer_issue_stage(stage, moved.outcome, cx));
        // The work may have gone on while the service was asked.
        this.report_issue_stage(chat, window, cx);
      });
    });
    self.issue_jobs.insert(id, job);
  }

  /// Forgets the retries after a move that settled the matter; otherwise notes the failure, schedules the next try and tells it.
  fn settle_issue_move(
    &mut self,
    chat: &Entity<Chat>,
    stage: IssueStage,
    outcome: IssueOutcome,
    failure: Option<(u64, String)>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let id = chat.read(cx).conversation.id.clone();
    if matches!(outcome, IssueOutcome::Moved | IssueOutcome::NotApplicable) {
      self.issue_holds.remove(&id);
      return;
    }
    let mut retry = self.issue_holds.get(&id).map(|hold| hold.retry).unwrap_or_default();
    let next = retry.failed(stage, outcome);
    // The timer belongs to the entry, so that forgetting the entry cancels it.
    let timer = next.retry_in.map(|wait| {
      let (chat, id) = (chat.downgrade(), id.clone());
      cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update_in(cx, |this, window, cx| {
          let Some(hold) = this.issue_holds.get_mut(&id) else { return };
          hold.retry.release();
          if let Some(chat) = chat.upgrade() {
            this.report_issue_stage(chat, window, cx);
          }
        });
      })
    });
    self.issue_holds.insert(id.clone(), IssueHold { retry, failed_at: Instant::now(), _timer: timer });
    let Some((_, message)) = failure.filter(|_| next.tell) else { return };
    // Every conversation waits for the same account, so they share one notification.
    let (key, connect) = match outcome {
      IssueOutcome::NoAccount => (SharedString::from("account"), true),
      _ => (SharedString::from(id.clone()), false),
    };
    let workspace = cx.entity().downgrade();
    let notification = crate::failure(message).id1::<IssueMoveFailure>(key).autohide(false).content(move |_, _, cx| {
      let (workspace, id) = (workspace.clone(), id.clone());
      let label = if connect { tr("commitConnectAnAccount") } else { tr("commonTryAgain") };
      h_flex()
        .pt_2()
        .child(Button::new("retry-issue-move").label(label).small().primary().on_click(cx.listener(move |this: &mut Notification, _, window, cx| {
          this.dismiss(window, cx);
          let _ = workspace.update(cx, |workspace, cx| {
            if connect {
              workspace.open_connect_account(None, window, cx);
            } else {
              workspace.retry_issue_move(&id, window, cx);
            }
          });
        })))
        .into_any_element()
    });
    window.push_notification(notification, cx);
  }

  /// The user asked to try the move of one conversation again.
  fn retry_issue_move(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(hold) = self.issue_holds.get_mut(id) {
      hold.retry.renew();
    }
    if let Some(chat) = self.chats.iter().find(|chat| chat.read(cx).conversation.id == id).cloned() {
      self.report_issue_stage(chat, window, cx);
    }
  }

  /// An account was connected or found fixed: every move still waiting is tried again.
  pub(super) fn retry_issue_moves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    for hold in self.issue_holds.values_mut() {
      hold.retry.renew();
    }
    self.report_holds.clear();
    // A report the service had refused may pass with the account as it is now.
    for chat in self.chats.clone() {
      chat.update(cx, |chat, cx| chat.retry_failed_reports(true, cx));
    }
    self.send_pending_issue_moves(window, cx);
  }

  /// The window was come back to, by when the connection may be too: moves out of automatic retries get one more.
  pub(super) fn wake_issue_moves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let mut woken = false;
    for hold in self.issue_holds.values_mut().filter(|hold| hold.failed_at.elapsed() >= WAKE_AFTER) {
      woken |= hold.retry.wake();
    }
    if woken {
      self.send_pending_issue_moves(window, cx);
    }
    // Reports out of automatic retries get one more, too.
    let mut reports = Vec::new();
    for (id, hold) in self.report_holds.iter_mut().filter(|(_, hold)| hold.failed_at.elapsed() >= WAKE_AFTER) {
      if hold.retry.wake() {
        reports.push(id.clone());
      }
    }
    for chat in self.chats.clone() {
      if reports.contains(&chat.read(cx).conversation.id) {
        self.retry_reports(chat, false, window, cx);
      }
    }
  }

  /// Looks at every conversation whose stage the service has not confirmed, as after a restart.
  pub(super) fn send_pending_issue_moves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    for chat in self.chats.clone() {
      // A report that did not get through before a restart has no retry scheduled, so it is due now.
      if !self.report_holds.contains_key(&chat.read(cx).conversation.id) {
        chat.update(cx, |chat, cx| chat.retry_failed_reports(false, cx));
      }
      let conversation = &chat.read(cx).conversation;
      if conversation.pending_issue_stage().is_some() || !conversation.solved.due().is_empty() {
        self.report_issue_stage(chat, window, cx);
      }
    }
  }
}
