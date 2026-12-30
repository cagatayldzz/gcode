//! The approval of a conversation's work as a paired phone asks for it: the same plan, commit, push and pull request as the
//! dialogs run, bound to what the phone showed. It never merges, which is a request of its own.

use super::*;
use std::path::Path;

/// What a phone is told about one conversation's work, gathered on the interface thread.
struct Seen {
  folder: PathBuf,
  open: Option<WorkBranch>,
  status: Status,
  answer: serde_json::Value,
}

/// The name of everything a plan would commit and push, with the patch of what is not committed yet. Reads the folder, so call
/// it off the interface thread.
fn publish_revision(folder: &Path, plan: &BranchPlan) -> Result<(String, String), String> {
  let current = ws_git::checked_out_branch(folder);
  let chosen = chosen_of(&plan.offers, &plan.files, &plan.parts, &plan.root);
  // The same reading as the commit's own, so that what is shown is what is committed.
  let patch = if plan.offers.is_empty() {
    String::new()
  } else if current.as_deref() == Some(plan.branch.as_str()) {
    ws_git::diff_files(folder, &chosen.whole)?
  } else {
    ws_git::prepare_work_commit(folder, &plan.branch, &chosen.parts, &chosen.whole)?.commit.map(|commit| commit.diff).unwrap_or_default()
  };
  let tip = ws_git::branch_tip(folder, &plan.branch).or_else(|| current.and_then(|current| ws_git::branch_tip(folder, &current)));
  let mut seen = format!("publish\0{}\0{}\0{}", plan.branch, plan.base, tip.unwrap_or_default());
  for offer in &plan.offers {
    seen.push_str(&format!("\0{}\0{}", offer.path.display(), offer.notes.join(",")));
  }
  seen.push('\0');
  seen.push_str(&patch);
  Ok((ws_git::content_name(seen.as_bytes())?, patch))
}

/// The name of a pushed branch whose pull request is still to be opened.
fn request_revision(folder: &Path, branch: &WorkBranch) -> Result<String, String> {
  let tip = ws_git::branch_tip(folder, &branch.name).ok_or_else(|| trf("branchesNoLocalBranch", &[&branch.name]))?;
  ws_git::content_name(format!("request\0{}\0{}\0{tip}", branch.name, branch.base).as_bytes())
}

// What the phone has the window read and do.
impl Workspace {
  /// The work that reads what approving would do now. `name` is the branch a conversation without one would get.
  pub(crate) fn remote_work_review(
    &self,
    chat: &Entity<Chat>,
    name: Option<String>,
    file: Option<String>,
    cx: &App,
  ) -> Result<crate::remote_views::Job, String> {
    let name = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
    let conversation = &chat.read(cx).conversation;
    let needs_branch = conversation.branch_for_work().is_none();
    if let Some(name) = name.as_deref().filter(|_| needs_branch) {
      self.check_branch_name(&conversation.folder, name, cx)?;
    }
    // Without a name the changed files are still listed, as they would go to the checked-out branch.
    let (_, plan) = self.planning(chat, needs_branch && name.is_none(), name.as_deref(), cx);
    let conversation = &chat.read(cx).conversation;
    let blocked = self.work_blocker(chat, cx);
    let points: Vec<serde_json::Value> = conversation
      .checkpoints
      .iter()
      .rev()
      .filter_map(|at| {
        let ws_conversation::Item::User { text, .. } = conversation.items.get(*at)? else { return None };
        let files = conversation.files_since(*at).len();
        let line: String = text.lines().next().unwrap_or_default().chars().take(80).collect();
        (files > 0).then(|| serde_json::json!({ "at": at, "text": line, "files": files }))
      })
      .take(20)
      .collect();
    let seen = Seen {
      folder: conversation.folder.clone(),
      open: conversation.open_branch().cloned(),
      status: conversation.board_status(),
      answer: serde_json::json!({
        "branch": name.clone().or_else(|| conversation.branch_for_work().map(str::to_string)),
        "base": conversation.open_branch().map(|branch| branch.base.clone()),
        "needs_branch": needs_branch,
        "step": "none",
        "blocked": blocked,
        "files": [],
        "committed": [],
        "commits": 0,
        "patch": null,
        "revision": null,
        "pushed": conversation.open_branch().is_some_and(|branch| branch.pushed),
        "pull_request": conversation.open_branch().and_then(|branch| branch.pull_request),
        "busy": self.remote_branch_busy(&conversation.id, cx),
        "problem": crate::workspace::branch_problem(&conversation.id, cx),
        "done": conversation.board_status() == Status::Done,
        "points": points,
      }),
    };
    let working = conversation.working || !conversation.waiting.is_empty();
    let unnamed = needs_branch && name.is_none();
    Ok(Box::new(move || {
      let Seen { folder, open, status, mut answer } = seen;
      // While a turn runs the files are not final, and outside a repository there is nothing to publish.
      if working || ws_git::repository_root(&folder).is_err() {
        return Ok(answer);
      }
      // What the branch already holds, read as the review of parallel work reads it.
      if let Some(branch) = open.as_ref().filter(|branch| ws_git::has_branch(&folder, &branch.name)) {
        let read = ws_remote::branch_review(&folder, &branch.name, &branch.base, None)?;
        answer["committed"] = read["files"].clone();
      }
      match (status, open) {
        (Status::PullRequest, Some(branch)) if branch.pull_request.is_none() => {
          answer["step"] = "open_pull_request".into();
          answer["revision"] = request_revision(&folder, &branch)?.into();
        }
        (Status::PullRequest, Some(_)) => answer["step"] = "merge".into(),
        (Status::Changed, open) => {
          let plan = plan()?;
          let known = open.is_some_and(|open| open.name == plan.branch);
          if plan.offers.is_empty() && plan.commits == 0 && !known {
            return Ok(answer);
          }
          let (revision, patch) = publish_revision(&folder, &plan)?;
          let files: Vec<serde_json::Value> = plan
            .offers
            .iter()
            .map(|offer| {
              let path = offer.path.to_string_lossy();
              let (added, removed) = ws_remote::work_counts(&patch, &path);
              let notes: Vec<String> = offer.notes.iter().map(|note| tr(note).to_string()).collect();
              // A possible secret is committed only when the user picks it on purpose.
              let secret = offer.notes.contains(&SECRET);
              serde_json::json!({ "path": path, "added": added, "removed": removed, "notes": notes, "secret": secret })
            })
            .collect();
          answer["files"] = files.into();
          answer["commits"] = plan.commits.into();
          answer["patch"] = file.map_or(serde_json::Value::Null, |file| ws_remote::work_file_patch(&patch, &file));
          answer["step"] = "publish".into();
          if !unnamed {
            answer["base"] = plan.base.into();
            answer["revision"] = revision.into();
          }
        }
        _ => {}
      }
      Ok(answer)
    }))
  }

  /// Carries out the approval of the review named `revision`: commits `files`, pushes the branch and opens its pull request,
  /// leaving out the steps that are done already. It returns once the work is under way.
  pub(crate) fn remote_work_approve(
    &mut self,
    chat: Entity<Chat>,
    revision: String,
    name: Option<String>,
    files: Vec<String>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if let Some(reason) = self.work_blocker(&chat, cx) {
      return Err(reason);
    }
    let conversation = &chat.read(cx).conversation;
    if !conversation.approvable() {
      return Err(tr("branchesConversationNo").into());
    }
    let (folder, open) = (conversation.folder.clone(), conversation.open_branch().cloned());
    if conversation.board_status() == Status::PullRequest {
      let branch = open.filter(|branch| branch.pull_request.is_none()).ok_or_else(|| tr("remoteWorkMoved").to_string())?;
      if request_revision(&folder, &branch)? != revision {
        return Err(tr("remoteWorkMoved").into());
      }
      self.open_request(chat, branch, Request::Open, window, cx);
      return Ok(());
    }
    let needs_branch = conversation.branch_for_work().is_none();
    let name = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty() && needs_branch);
    if needs_branch {
      let name = name.as_deref().ok_or_else(|| tr("branchesCreateFirst").to_string())?;
      self.check_branch_name(&folder, name, cx)?;
    }
    let (id, plan) = self.planning(&chat, false, name.as_deref(), cx);
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let (checked, expected) = (folder.clone(), revision.clone());
    self.run_branch_job(
      id,
      move || {
        let mut plan = plan()?;
        if publish_revision(&folder, &plan)?.0 != revision {
          return Err(tr("remoteWorkMoved").to_string());
        }
        let offered = |file: &String| plan.offers.iter().any(|offer| offer.path == Path::new(file));
        if !files.iter().all(offered) {
          return Err(tr("remoteWorkMoved").to_string());
        }
        for offer in &mut plan.offers {
          offer.chosen = files.iter().any(|file| offer.path == Path::new(file));
        }
        Ok(plan)
      },
      move |this, plan, window, cx| {
        let nothing = !plan.offers.iter().any(|offer| offer.chosen);
        // What is on the branch already is pushed without another commit, as after a push that failed.
        if nothing && !plan.offers.is_empty() && plan.commits == 0 {
          this.branch_job_failure(&chat.read(cx).conversation.id.clone(), tr("commonChooseLeastOne").to_string(), window, cx);
          return;
        }
        if let Some(name) = name {
          if let Err(error) = this.apply_branch_name(&chat, &name, window, cx) {
            this.branch_job_failure(&chat.read(cx).conversation.id.clone(), error, window, cx);
            return;
          }
        }
        let chosen = chosen_of(&plan.offers, &plan.files, &plan.parts, &plan.root);
        let target = WorkBranch { name: plan.branch, base: plan.base, merged: false, pushed: false, pull_request: None, aside: false };
        if nothing {
          this.push_conversation(chat, target, Request::Open, window, cx);
        } else {
          // Read once more by the commit itself, since the folder is shared with others. Planned only now, with the branch
          // that was just named.
          let (_, again) = this.planning(&chat, false, None, cx);
          let verify: Verify = Box::new(move || {
            let (now, _) = publish_revision(&checked, &again()?)?;
            (now == expected).then_some(()).ok_or_else(|| tr("remoteWorkMoved").to_string())
          });
          this.commit_verified(chat, target, chosen, After::Push, Some(verify), window, cx);
        }
      },
      window,
      cx,
    );
    Ok(())
  }
}
