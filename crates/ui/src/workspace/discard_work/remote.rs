//! Discarding the work of a conversation as a paired phone asks for it: what would go is read and named first, and the discard
//! of the dialog runs only while that name still holds.

use super::*;

/// The name of what a discard would remove, the present content of its files included.
fn discard_revision(prepared: &Prepared, plan: &DiscardPlan) -> Result<String, String> {
  let root = ws_git::repository_root(&prepared.folder)?;
  let mut seen = format!("{plan:?}\0{:?}\0{:?}\0{}", prepared.pushed, prepared.request, prepared.merged).into_bytes();
  for file in &plan.files {
    // A file that is gone is told apart from an empty one.
    let content = std::fs::read(root.join(file)).ok().map(|bytes| ws_git::content_name(&bytes)).transpose()?;
    seen.extend_from_slice(format!("\0{content:?}").as_bytes());
  }
  for (branch, _) in prepared.work.branch.iter() {
    seen.extend_from_slice(format!("\0{:?}", ws_git::branch_tip(&prepared.folder, branch)).as_bytes());
  }
  ws_git::content_name(&seen)
}

// What the phone has the window read and do.
impl Workspace {
  /// The work that reads what discarding would remove.
  pub(crate) fn remote_discard_preview(&self, chat: &Entity<Chat>, cx: &App) -> Result<crate::remote_views::Job, String> {
    if let Some(reason) = self.work_blocker(chat, cx) {
      return Err(reason);
    }
    let inputs = self.discard_inputs(chat, cx);
    Ok(Box::new(move || {
      let prepared = inputs.prepare()?;
      let plan = ws_git::plan_discard(&prepared.folder, &prepared.work)?;
      let revision = discard_revision(&prepared, &plan)?;
      let effect = !plan.files.is_empty()
        || plan.deleted_branch.is_some()
        || plan.rewound_branch.is_some()
        || prepared.pushed.is_some()
        || prepared.request.is_some();
      Ok(serde_json::json!({
        "files": plan.files,
        "kept": plan.kept,
        "commits": plan.commits,
        "deleted_branch": plan.deleted_branch,
        "rewound_branch": plan.rewound_branch,
        "staying": plan.staying,
        "pushed": prepared.pushed,
        "pull_request": prepared.request,
        "revision": effect.then_some(revision),
      }))
    }))
  }

  /// Discards the work previewed as `revision`. It returns once that is under way; a refusal or failure is told with the review.
  pub(crate) fn remote_discard(
    &mut self,
    chat: Entity<Chat>,
    revision: String,
    branch: Option<String>,
    request: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if let Some(reason) = self.work_blocker(&chat, cx) {
      return Err(reason);
    }
    super::super::remote_tasks::clear_branch_problem(&chat.read(cx).conversation.id.clone(), cx);
    let (named, number) = (branch.clone(), request);
    let verify: Verify = Box::new(move |prepared| {
      let plan = ws_git::plan_discard(&prepared.folder, &prepared.work)?;
      // Only the branch and the request that were shown can be removed on the remote.
      let shown = named.is_none_or(|named| prepared.pushed.as_ref() == Some(&named)) && number.is_none_or(|number| prepared.request == Some(number));
      (shown && discard_revision(prepared, &plan)? == revision).then_some(()).ok_or_else(|| tr("remoteWorkMoved").to_string())
    });
    self.discard(chat, branch, request, Some(verify), window, cx);
    Ok(())
  }
}
