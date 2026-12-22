//! The two statuses that change the repository: *On branch* commits the work of a conversation to a branch named after the project,
//! *Merged* merges that branch once the user approves it. Both ask in a dialog first, and the status follows only when Git is done.

use super::commit_box::commit_key_store;
use super::*;
use crate::chat::Chat;
use std::collections::HashSet;
use ws_commitgen::DEFAULT_INSTRUCTIONS;
use ws_conversation::{Status, WorkBranch};

/// One changed file the dialog offers to commit.
struct Offer {
  /// Relative to the repository.
  path: PathBuf,
  /// Where a renamed file was before, which is committed along with it.
  from: Option<PathBuf>,
  /// What the user should know before committing it.
  notes: Vec<&'static str>,
  chosen: bool,
}

/// What the dialog that asks for a branch is about.
struct BranchPlan {
  branch: String,
  base: String,
  offers: Vec<Offer>,
}

/// The list of changed files in the dialog, with a box to tick for each.
struct FileChoice {
  offers: Vec<Offer>,
}

impl FileChoice {
  /// The ticked files, with the old places of the renamed ones.
  fn chosen(&self) -> Vec<PathBuf> {
    self.offers.iter().filter(|offer| offer.chosen).flat_map(|offer| [Some(offer.path.clone()), offer.from.clone()]).flatten().collect()
  }
}

impl Render for FileChoice {
  /// A row for each file: its box and path, and under them what to look out for.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (warning, border) = (cx.theme().warning, cx.theme().border);
    let rows = self.offers.iter().map(|offer| {
      let path = offer.path.clone();
      v_flex()
        .gap_0p5()
        .child(
          Checkbox::new(SharedString::from(format!("branch-file-{}", path.display())))
            .label(path.display().to_string())
            .checked(offer.chosen)
            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
              if let Some(offer) = this.offers.iter_mut().find(|offer| offer.path == path) {
                offer.chosen = *checked;
              }
              cx.notify();
            })),
        )
        .children((!offer.notes.is_empty()).then(|| div().pl_6().text_xs().text_color(warning).child(offer.notes.join(" · "))))
    });
    v_flex()
      .id("branch-files")
      .max_h_64()
      .overflow_y_scrollbar()
      .gap_2()
      .p_2()
      .border_1()
      .border_color(border)
      .rounded_md()
      .children(rows.collect::<Vec<_>>())
  }
}

/// A path that can be compared with another one: without links in it, also when the file itself is gone.
fn settled(path: &Path) -> PathBuf {
  let resolved = path.canonicalize().ok().or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)));
  resolved.unwrap_or_else(|| path.to_owned())
}

/// Reads what can be committed: the changed files of the folder, those the conversation wrote (`own`) ticked. `others` are the files
/// other open conversations of the same folder wrote.
fn plan_branch(folder: &Path, open: Option<WorkBranch>, code: &str, own: &[PathBuf], others: &[PathBuf]) -> Result<BranchPlan, String> {
  let current = ws_git::checked_out_branch(folder).ok_or("Open a Git repository with a branch checked out first.")?;
  // Further work goes on top of the branch that still waits, unless somebody removed it.
  let open = open.filter(|open| ws_git::has_branch(folder, &open.name));
  let (branch, base) = match open {
    Some(open) => (open.name, open.base),
    None => (ws_git::next_work_branch(folder, code)?, current),
  };
  let summary = ws_git::summary(folder).ok_or("The changes of the project could not be read.")?;
  if !summary.is_known() {
    return Err("The changes of the project could not be read. Refresh and try again.".into());
  }
  if summary.changes.is_empty() {
    return Err("There are no uncommitted changes to put on a branch.".into());
  }
  let root = ws_git::repository_root(folder)?;
  let own: HashSet<PathBuf> = own.iter().map(|path| settled(path)).collect();
  let others: HashSet<PathBuf> = others.iter().map(|path| settled(path)).collect();
  // The same check as before a commit message is asked for; it reads the kind and the place, never the value.
  let paths: Vec<PathBuf> = summary.changes.iter().map(|change| change.path.clone()).collect();
  let findings: HashSet<PathBuf> =
    ws_commitgen::scan_diff(&ws_git::diff_files(folder, &paths)?).into_iter().filter_map(|finding| finding.file).map(PathBuf::from).collect();
  let mut offers: Vec<Offer> = summary
    .changes
    .into_iter()
    .map(|change| {
      let place = settled(&root.join(&change.path));
      let notes = [
        (others.contains(&place), "Another conversation changed this file too"),
        (findings.contains(&change.path), "May contain a key, token or password"),
      ];
      let notes = notes.into_iter().filter_map(|(applies, note)| applies.then_some(note)).collect();
      Offer { chosen: own.contains(&place), path: change.path, from: change.from, notes }
    })
    .collect();
  // The conversation's own files come first; the rest are there for what it changed through commands.
  offers.sort_by_key(|offer| !offer.chosen);
  Ok(BranchPlan { branch, base, offers })
}

/// The number with its noun.
fn counted(count: usize, noun: &str) -> String {
  format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

impl Workspace {
  /// Whether a job on the repository can start for this conversation; says why when it cannot.
  fn can_change_branch(&self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let conversation = &chat.read(cx).conversation;
    let problem = if self.branch_jobs.contains_key(&conversation.id) {
      "The branch of this conversation is still being worked on."
    } else if conversation.working || !conversation.waiting.is_empty() {
      "Wait until the assistant has finished."
    } else {
      return true;
    };
    window.push_notification(Notification::info(problem), cx);
    false
  }

  /// Runs `work` in the background as the job of a conversation, then hands its result to `done`. The workspace owns the job.
  fn run_branch_job<T: Send + 'static>(
    &mut self,
    id: String,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let work = cx.background_executor().spawn(async move { work() });
    let key = id.clone();
    let job = cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.branch_jobs.remove(&key);
        match result {
          Ok(result) => done(this, result, window, cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
        cx.notify();
      });
    });
    self.branch_jobs.insert(id, job);
  }

  /// Asks which files to commit to the branch of a conversation, and does it once the user confirms.
  pub(super) fn ask_to_branch(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    // Without a key there is no message, so this is settled before anything is asked.
    if self.settings.read(cx).commitgen.needs_api_key() {
      window.push_notification(crate::failure("Add your API key to generate commit messages."), cx);
      self.open_commit_settings(window, cx);
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let (own, open) = (conversation.written_files(), conversation.open_branch().cloned());
    let name = self.projects.projects.iter().find(|entry| entry.path == project).map_or_else(|| Project::new(project).name(), Project::name);
    // Files are committed whole, so the user is told when one also holds the unfinished work of another conversation.
    let others: Vec<PathBuf> = self
      .chats
      .iter()
      .map(|other| &other.read(cx).conversation)
      .filter(|other| other.id != id && other.folder == folder && !other.archived)
      .filter(|other| !matches!(other.board_status(), Status::Done | Status::Merged))
      .flat_map(|other| other.written_files())
      .collect();
    self.run_branch_job(
      id,
      move || plan_branch(&folder, open, &ws_git::project_code(&name), &own, &others),
      move |this, plan, window, cx| this.confirm_branch(chat, plan, window, cx),
      window,
      cx,
    );
  }

  /// The dialog before work is committed to a branch.
  fn confirm_branch(&mut self, chat: Entity<Chat>, plan: BranchPlan, window: &mut Window, cx: &mut Context<Self>) {
    let BranchPlan { branch, base, offers } = plan;
    let title = SharedString::from(format!("Commit this work to {branch}?"));
    let description = SharedString::from(format!(
      "The ticked files are committed to {branch} with a generated message; their changes are sent to your commit message service. \
       {base} gets nothing until you approve the merge, and the files in the folder stay as they are."
    ));
    let files = cx.new(|_| FileChoice { offers });
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, files, branch, base) = (workspace.clone(), chat.clone(), files.clone(), branch.clone(), base.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).child(files.clone()).confirm().ok_text("Commit to branch").on_ok(
        move |_, window, cx| {
          let chosen = files.read(cx).chosen();
          // The dialog stays open until there is something to commit.
          if chosen.is_empty() {
            window.push_notification(crate::failure("Choose at least one file to commit."), cx);
            return false;
          }
          let target = WorkBranch { name: branch.clone(), base: base.clone(), merged: false };
          workspace.update(cx, |this, cx| this.commit_to_branch(chat.clone(), target, chosen, window, cx));
          true
        },
      )
    });
  }

  /// Writes the message and commits the files to the branch, then moves the conversation to *On branch*.
  fn commit_to_branch(&mut self, chat: Entity<Chat>, target: WorkBranch, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let store = commit_key_store(cx);
    let (mut config, instructions) = {
      let model = self.settings.read(cx);
      (model.commitgen.clone(), model.preferences.commit_instructions.clone().unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string()))
    };
    window.push_notification(Notification::info(format!("Writing the commit message for {}…", target.name)), cx);
    let branch = target.name.clone();
    self.run_branch_job(
      id,
      move || {
        // The files are read first, so that edits made while the message is written are not committed under it.
        let commit = ws_git::prepare_branch_commit(&folder, &branch, &files)?;
        // Reading the key starts a system program, so it happens here, off the interface thread.
        config.resolve_api_key(&store);
        let (message, _) = ws_commitgen::generate_with_status(&config, &instructions, &commit.diff, || false)?;
        commit.publish(&folder, &message.summary, &message.description)?;
        Ok(message.summary)
      },
      move |this, summary, window, cx| {
        window.push_notification(Notification::success(format!("Committed to {}: {summary}", target.name)), cx);
        chat.update(cx, |chat, cx| {
          chat.set_branch(target, cx);
          // A message sent meanwhile put the conversation back to work, and its new changes are not on the branch.
          if !chat.conversation.working {
            chat.set_status(Status::Branched, cx);
          }
        });
        this.refresh_job_status(&project, cx);
      },
      window,
      cx,
    );
  }

  /// Asks before the branch of a conversation is merged, and does it once the user confirms.
  pub(super) fn ask_to_merge(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(target) = conversation.open_branch().cloned() else {
      window.push_notification(crate::failure("This conversation has no branch to merge. Move it to On branch first."), cx);
      return;
    };
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let (branch, base) = (target.name.clone(), target.base.clone());
    self.run_branch_job(
      id,
      move || {
        let review = ws_git::review_branch(&folder, &branch, &base)?;
        if review.conflicts.is_empty() {
          return Ok(review);
        }
        let files: Vec<String> = review.conflicts.iter().take(3).map(|file| file.display().to_string()).collect();
        let more = if review.conflicts.len() > files.len() { ", …" } else { "" };
        Err(format!("{branch} conflicts with {base} in {}{more}. Bring {branch} up to date with {base}, then approve it again.", files.join(", ")))
      },
      move |this, review, window, cx| this.confirm_merge(chat, target, review, window, cx),
      window,
      cx,
    );
  }

  /// The dialog before a branch is merged.
  fn confirm_merge(&mut self, chat: Entity<Chat>, target: WorkBranch, review: ws_git::BranchReview, window: &mut Window, cx: &mut Context<Self>) {
    let title = SharedString::from(format!("Merge {} into {}?", target.name, target.base));
    let description = SharedString::from(if review.commits == 0 {
      format!("{} is already part of {}. The conversation is only marked as merged.", target.name, target.base)
    } else {
      format!(
        "{} with {} will be merged into {}. Nothing is pushed.",
        counted(review.commits, "commit"),
        counted(review.files.len(), "changed file"),
        target.base
      )
    });
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, target) = (workspace.clone(), chat.clone(), target.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).confirm().ok_text("Approve and merge").on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| this.merge_conversation(chat.clone(), target.clone(), window, cx));
          true
        },
      )
    });
  }

  /// Merges the branch, then moves the conversation to *Merged*.
  fn merge_conversation(&mut self, chat: Entity<Chat>, target: WorkBranch, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let (branch, base) = (target.name.clone(), target.base.clone());
    self.run_branch_job(
      id,
      move || ws_git::merge_work_branch(&folder, &branch, &base),
      move |this, merge, window, cx| {
        let mut said = format!("Merged {} into {}.", target.name, target.base);
        if !merge.kept.is_empty() {
          said.push_str(&format!(" {} with newer edits stay uncommitted.", counted(merge.kept.len(), "file")));
        }
        window.push_notification(Notification::success(said), cx);
        if let Some(warning) = merge.warning {
          window.push_notification(crate::failure(warning), cx);
        }
        chat.update(cx, |chat, cx| {
          chat.set_branch(WorkBranch { merged: true, ..target }, cx);
          if !chat.conversation.working {
            chat.set_status(Status::Merged, cx);
          }
        });
        this.settle_job(&project, cx);
      },
      window,
      cx,
    );
  }
}
