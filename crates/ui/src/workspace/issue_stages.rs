//! Keeps the issue a conversation was started from in step with its work: in progress while it is worked on, in review once its
//! pull request is open, and closed once a commit brought the work to the base.

use super::work_branches::repository_of;
use super::*;
use crate::chat::Chat;
use crate::inbox::data::Signed;
use crate::strings::trf;
use ws_conversation::IssueStage;

/// The comment on a closed issue. It is read by others, so it is English and holds only what the commit itself says.
fn delivery_comment(folder: &Path, commit: &str, pull_request: Option<u64>) -> String {
  let request = pull_request.map(|number| format!(" through #{number}")).unwrap_or_default();
  let subject = ws_git::commit_detail(folder, commit).map(|detail| format!("\n\n> {}", detail.info.summary)).unwrap_or_default();
  format!("Done in commit {commit}{request}.{subject}")
}

/// What a move of an issue did: the report of a closed one, and why the move failed.
struct Moved {
  /// The issue that was to be closed, with its commit and why that failed.
  report: Option<(u64, String, Option<String>)>,
  error: Option<String>,
}

impl Workspace {
  /// Moves the issue of a conversation when its work has reached another stage. Called on every change of the conversation, so
  /// everything before the background work is cheap.
  pub(super) fn report_issue_stage(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    // An answer to the question whether the pushed base resolves the issue is read first; it may finish the issue right here.
    if chat.update(cx, |chat, cx| chat.read_issue_answer(cx)) {
      self.check_bases(cx);
    }
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    // One move at a time, so that a slow one cannot arrive after the next; its end looks again.
    if self.issue_jobs.contains_key(&id) || self.report_solved_issues(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(stage) = conversation.next_issue_stage() else { return };
    let (folder, items) = (conversation.folder.clone(), conversation.items.clone());
    let pull_request = conversation.branch.as_ref().and_then(|branch| branch.pull_request);
    let delivered = conversation.delivered.clone();
    let verified = conversation.issue_check.resolved.clone();
    let settings = self.settings.read(cx);
    let (accounts, comments) = (settings.accounts.clone(), settings.preferences.comment_on_issues);
    // Noted before it is asked, so that a refusal is told once and not asked again on every change.
    chat.update(cx, |chat, cx| chat.set_issue_stage(stage, cx));
    let work = cx.background_executor().spawn(async move {
      let mut report = None;
      let moved = (|| -> Result<(), String> {
        // Outside a repository of a connected account there is no issue to move.
        let Ok((connection, repository)) = repository_of(&accounts, &folder) else { return Ok(()) };
        let name = format!("{}/{}", repository.namespace, repository.name);
        let Some(issue) = ws_conversation::linked_issue(&items, &name) else { return Ok(()) };
        let status = match stage {
          IssueStage::InProgress => ws_hosting::IssueStatus::InProgress,
          IssueStage::InReview => ws_hosting::IssueStatus::InReview,
          IssueStage::Done => ws_hosting::IssueStatus::Done,
        };
        let failed = |error: ws_hosting::HostingError| trf("issueStagesNotMoved", &[&issue, &status.name(), &error]);
        // A branch removed on the remote also finishes a conversation, though its request may have been closed unmerged.
        if let Some(number) = pull_request.filter(|_| stage == IssueStage::Done && verified.is_none()) {
          if !ws_hosting::pull_request_merged(&connection, &repository, number).map_err(failed)? {
            return Ok(());
          }
        }
        if stage != IssueStage::Done {
          return ws_hosting::set_issue_status(&connection, &repository, issue, status).map_err(failed);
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
        let closed = match signed.tracker() {
          Some(tracker) => ws_tracker::deliver(&tracker, issue, comment.as_deref().map(|body| (body, commit.as_str())), true)
            .map_err(|error| trf("issueStagesNotClosed", &[&issue, &error])),
          None => return Ok(()),
        };
        report = Some((issue, commit, closed.clone().err()));
        closed?;
        ws_hosting::set_issue_status(&signed.connection, &signed.repository, issue, status).map_err(failed)
      })();
      Moved { report, error: moved.err() }
    });
    let key = id.clone();
    let job = cx.spawn_in(window, async move |this, cx| {
      let moved = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.issue_jobs.remove(&key);
        // Kept with the conversation, where a failed one can be tried again.
        if let Some((issue, commit, error)) = moved.report {
          chat.update(cx, |chat, cx| chat.record_issue_report(issue, commit, error, cx));
        }
        if let Some(error) = moved.error {
          window.push_notification(crate::failure(error), cx);
        }
        // The work may have gone on while the service was asked.
        this.report_issue_stage(chat, window, cx);
      });
    });
    self.issue_jobs.insert(id, job);
  }
}
