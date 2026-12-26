//! Keeps the issue a conversation was started from in step with its work: in progress while it is worked on, in review once its
//! pull request is open, and closed once a commit brought the work to the base.

use super::work_branches::repository_of;
use super::*;
use crate::chat::Chat;
use crate::inbox::data::Signed;
use crate::strings::trf;
use ws_conversation::IssueStage;

/// Closes the issue of delivered work and, with `comment`, says under it which commit did that. Neither asks an assistant or a
/// model, so no tokens are spent.
fn close_issue(signed: &Signed, issue: u64, comment: Option<String>) -> Result<(), String> {
  let Some(tracker) = signed.tracker() else { return Ok(()) };
  // Asked for by itself: the status below changes nothing in a repository without issue statuses.
  tracker.close(issue, None).map_err(|error| trf("issueStagesNotClosed", &[&issue, &error]))?;
  if let Some(comment) = comment {
    tracker.comment(issue, &comment).map_err(|error| trf("issueStagesNotCommented", &[&issue, &error]))?;
  }
  Ok(())
}

/// The comment on a closed issue. It is read by others, so it is English and holds only what the commit itself says.
fn delivery_comment(folder: &Path, commit: &str, pull_request: Option<u64>) -> String {
  let request = pull_request.map(|number| format!(" through #{number}")).unwrap_or_default();
  let subject = ws_git::commit_detail(folder, commit).map(|detail| format!("\n\n> {}", detail.info.summary)).unwrap_or_default();
  format!("Done in commit {commit}{request}.{subject}")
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
    if self.issue_jobs.contains_key(&id) {
      return;
    }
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
      let comment = match delivered {
        Some(commit) => Some(delivery_comment(&folder, &commit, pull_request)),
        None => verified.map(|commit| format!("Verified as resolved in commit {commit}.")),
      };
      let comment = comment.filter(|_| comments);
      let signed = Signed { connection, repository };
      close_issue(&signed, issue, comment)?;
      ws_hosting::set_issue_status(&signed.connection, &signed.repository, issue, status).map_err(failed)
    });
    let key = id.clone();
    let job = cx.spawn_in(window, async move |this, cx| {
      let result: Result<(), String> = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.issue_jobs.remove(&key);
        if let Err(error) = result {
          window.push_notification(crate::failure(error), cx);
        }
        // The work may have gone on while the service was asked.
        this.report_issue_stage(chat, window, cx);
      });
    });
    self.issue_jobs.insert(id, job);
  }
}
