//! Keeps the issue a conversation was started from in step with its work: in progress while it is worked on, in review once its
//! pull request is open, and done when that is merged.

use super::work_branches::repository_of;
use super::*;
use crate::chat::Chat;
use crate::strings::trf;
use ws_conversation::IssueStage;

impl Workspace {
  /// Moves the issue of a conversation when its work has reached another stage. Called on every change of the conversation, so
  /// everything before the background work is cheap.
  pub(super) fn report_issue_stage(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    // One move at a time, so that a slow one cannot arrive after the next; its end looks again.
    if self.issue_jobs.contains_key(&id) {
      return;
    }
    let Some(stage) = conversation.next_issue_stage() else { return };
    let (folder, items) = (conversation.folder.clone(), conversation.items.clone());
    let pull_request = conversation.branch.as_ref().and_then(|branch| branch.pull_request);
    let accounts = self.settings.read(cx).accounts.clone();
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
      if let Some(number) = pull_request.filter(|_| stage == IssueStage::Done) {
        if !ws_hosting::pull_request_merged(&connection, &repository, number).map_err(failed)? {
          return Ok(());
        }
      }
      ws_hosting::set_issue_status(&connection, &repository, issue, status).map_err(failed)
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
