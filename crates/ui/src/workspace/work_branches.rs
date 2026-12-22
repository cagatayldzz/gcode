//! The two statuses that change the repository: *On branch* commits the work of a conversation to a branch, *Merged* commits what is
//! left of finished work and merges that branch into the checked-out one. Every conversation has a branch of its own, whose name (after
//! the project) is kept for it from the start. Both ask in a dialog first, and the status follows only when Git is done.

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
  /// How many commits the branch already has that its base lacks.
  commits: usize,
}

/// What decides which branch the work of a conversation goes to.
struct BranchNames {
  /// Its branch that still waits to be merged.
  open: Option<WorkBranch>,
  /// The name kept for its branch.
  kept: Option<String>,
  /// The code of the project, for a new name.
  code: String,
  /// The names other conversations keep or use.
  taken: Vec<String>,
}

/// What follows once the work is committed to its branch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
  /// The conversation stands at *On branch*.
  Wait,
  /// The branch is merged at once: the user confirmed both together.
  Merge,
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

/// Reads what can be committed: the changed files of the folder that the branch lacks, those of the conversation (`own`) ticked. `others` are the files
/// other open conversations of the same folder wrote.
fn plan_branch(folder: &Path, names: BranchNames, own: &[PathBuf], others: &[PathBuf]) -> Result<BranchPlan, String> {
  let BranchNames { open, kept, code, taken } = names;
  let current = ws_git::checked_out_branch(folder).ok_or("Open a Git repository with a branch checked out first.")?;
  // Further work goes on top of the branch that still waits, unless somebody removed it.
  let open = open.filter(|open| ws_git::has_branch(folder, &open.name));
  let (branch, base) = match (open, kept.filter(|name| !ws_git::has_branch(folder, name))) {
    (Some(open), _) => (open.name, open.base),
    (None, Some(kept)) => (kept, current.clone()),
    // The kept name was used up by a merged branch, or somebody made a branch of that name meanwhile.
    (None, None) => (ws_git::next_work_branch(folder, &code, &taken)?, current.clone()),
  };
  let summary = ws_git::summary(folder).ok_or("The changes of the project could not be read.")?;
  if !summary.is_known() {
    return Err("The changes of the project could not be read. Refresh and try again.".into());
  }
  let exists = ws_git::has_branch(folder, &branch);
  let commits = if exists { ws_git::review_branch(folder, &branch, &base)?.commits } else { 0 };
  let root = ws_git::repository_root(folder)?;
  let own: HashSet<PathBuf> = own.iter().map(|path| settled(path)).collect();
  let others: HashSet<PathBuf> = others.iter().map(|path| settled(path)).collect();
  // The same check as before a commit message is asked for; it reads the kind and the place, never the value.
  let mut paths: Vec<PathBuf> = summary.changes.iter().map(|change| change.path.clone()).collect();
  // The folder still shows what was committed to a branch that is not checked out, and that needs no second commit.
  if exists && branch != current {
    let missing = ws_git::missing_on_branch(folder, &branch, &paths)?;
    paths.retain(|path| missing.contains(path));
  }
  let kept: HashSet<PathBuf> = paths.iter().cloned().collect();
  let findings: HashSet<PathBuf> =
    ws_commitgen::scan_diff(&ws_git::diff_files(folder, &paths)?).into_iter().filter_map(|finding| finding.file).map(PathBuf::from).collect();
  let mut offers: Vec<Offer> = summary
    .changes
    .into_iter()
    .filter(|change| kept.contains(&change.path))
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
  Ok(BranchPlan { branch, base, offers, commits })
}

/// The number with its noun.
fn counted(count: usize, noun: &str) -> String {
  format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

impl Workspace {
  /// The branch names of every conversation, so that no two get the same one.
  fn taken_branches(&self, cx: &App) -> Vec<String> {
    let names = self.chats.iter().flat_map(|chat| {
      let conversation = &chat.read(cx).conversation;
      [conversation.branch.as_ref().map(|branch| branch.name.clone()), conversation.branch_name.clone()]
    });
    names.flatten().collect()
  }

  /// The code the branches of a project start with.
  fn branch_code(&self, project: &Path) -> String {
    let entry = self.projects.projects.iter().find(|entry| entry.path == project);
    ws_git::project_code(&entry.map_or_else(|| Project::new(project.to_owned()).name(), Project::name))
  }

  /// Keeps a branch name for every conversation that has none yet, the oldest first. One after the other, since each name depends on
  /// those before it; a conversation outside a repository is passed over. Conversations added meanwhile have their turn too.
  pub(super) fn keep_branch_names(&mut self, cx: &mut Context<Self>) {
    if self.naming_branches.is_some() {
      return;
    }
    self.naming_branches = Some(cx.spawn(async move |this, cx| {
      let mut passed: HashSet<String> = HashSet::new();
      loop {
        let next = this.update(cx, |this, cx| {
          let waiting = this.chats.iter().filter(|chat| {
            let conversation = &chat.read(cx).conversation;
            conversation.own_branch().is_none() && !passed.contains(&conversation.id)
          });
          let next = waiting.min_by_key(|chat| chat.read(cx).conversation.updated).cloned();
          // Cleared in the same step that finds nothing left, so that a conversation added next starts a new round.
          if next.is_none() {
            this.naming_branches = None;
          }
          next.map(|chat| {
            let conversation = &chat.read(cx).conversation;
            let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
            (chat.downgrade(), id, folder, this.branch_code(&conversation.project), this.taken_branches(cx))
          })
        });
        let Ok(Some((chat, id, folder, code, taken))) = next else { return };
        let name = cx.background_executor().spawn(async move { ws_git::next_work_branch(&folder, &code, &taken) }).await;
        passed.insert(id);
        let Ok(name) = name else { continue };
        let kept = this.update(cx, |_, cx| {
          let _ = chat.update(cx, |chat, cx| {
            // Its work may have been committed while the name was looked for.
            if chat.conversation.own_branch().is_none() {
              chat.keep_branch_name(name, cx);
            }
          });
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
    }));
  }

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

  /// Whether a commit message can be written; without a key it says so and opens the page where one is added.
  fn can_write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if !self.settings.read(cx).commitgen.needs_api_key() {
      return true;
    }
    window.push_notification(crate::failure("Add your API key to generate commit messages."), cx);
    self.open_commit_settings(window, cx);
    false
  }

  /// Asks which files to commit to the branch of a conversation, and does it once the user confirms.
  pub(super) fn ask_to_branch(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    // Without a key there is no message, so this is settled before anything is asked.
    if !self.can_change_branch(&chat, window, cx) || !self.can_write_message(window, cx) {
      return;
    }
    self.plan_work(
      chat,
      |this, chat, plan, window, cx| {
        if plan.offers.is_empty() {
          window.push_notification(crate::failure("There are no uncommitted changes to put on a branch."), cx);
        } else {
          this.confirm_branch(chat, plan, After::Wait, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Reads in the background what the conversation has to commit and where to, and hands it to `done`.
  fn plan_work(
    &mut self,
    chat: Entity<Chat>,
    done: impl FnOnce(&mut Self, Entity<Chat>, BranchPlan, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let own = conversation.own_files();
    let names = BranchNames {
      open: conversation.open_branch().cloned(),
      kept: conversation.branch_name.clone(),
      code: self.branch_code(&project),
      taken: self.taken_branches(cx),
    };
    // Files are committed whole, so the user is told when one also holds the unfinished work of another conversation.
    let others: Vec<PathBuf> = self
      .chats
      .iter()
      .map(|other| &other.read(cx).conversation)
      .filter(|other| other.id != id && other.folder == folder && !other.archived)
      .filter(|other| other.board_status() != Status::Merged)
      .flat_map(|other| other.own_files())
      .collect();
    self.run_branch_job(
      id,
      move || plan_branch(&folder, names, &own, &others),
      move |this, plan, window, cx| done(this, chat, plan, window, cx),
      window,
      cx,
    );
  }

  /// The dialog before work is committed to a branch, and with `After::Merge` also merged.
  fn confirm_branch(&mut self, chat: Entity<Chat>, plan: BranchPlan, after: After, window: &mut Window, cx: &mut Context<Self>) {
    let BranchPlan { branch, base, offers, commits } = plan;
    let sent = "with a generated message; their changes are sent to your commit message service.";
    let (title, description, action) = match after {
      After::Wait => (
        format!("Commit this work to {branch}?"),
        format!("The ticked files are committed to {branch} {sent} {base} gets nothing until you merge."),
        "Commit to branch",
      ),
      After::Merge => {
        // Commits that are there already go along, whoever made them.
        let along = if commits > 0 { format!(" {} already on {branch} will be merged too.", counted(commits, "commit")) } else { String::new() };
        (
          format!("Merge this work into {base}?"),
          format!("The ticked files are committed to {branch} {sent} Then {branch} is merged into {base}.{along} Nothing is pushed."),
          "Merge",
        )
      }
    };
    let (title, description) = (SharedString::from(title), SharedString::from(description));
    let files = cx.new(|_| FileChoice { offers });
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, files, branch, base) = (workspace.clone(), chat.clone(), files.clone(), branch.clone(), base.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).child(files.clone()).confirm().ok_text(action).on_ok(
        move |_, window, cx| {
          let chosen = files.read(cx).chosen();
          let target = WorkBranch { name: branch.clone(), base: base.clone(), merged: false };
          // What is on the branch already can be merged without another commit.
          if chosen.is_empty() && after == After::Merge && commits > 0 {
            workspace.update(cx, |this, cx| this.merge_conversation(chat.clone(), target, window, cx));
            return true;
          }
          // The dialog stays open until there is something to commit.
          if chosen.is_empty() {
            window.push_notification(crate::failure("Choose at least one file to commit."), cx);
            return false;
          }
          workspace.update(cx, |this, cx| this.commit_to_branch(chat.clone(), target, chosen, after, window, cx));
          true
        },
      )
    });
  }

  /// Writes the message and commits the files to the branch, then moves the conversation to *On branch* or goes on to merge it.
  fn commit_to_branch(
    &mut self,
    chat: Entity<Chat>,
    target: WorkBranch,
    files: Vec<PathBuf>,
    after: After,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_change_branch(&chat, window, cx) || !self.can_write_message(window, cx) {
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
        // The branch the folder shows takes an ordinary commit, which also keeps the folder in step with it.
        if ws_git::checked_out_branch(&folder).as_deref() == Some(branch.as_str()) {
          let diff = ws_git::diff_files(&folder, &files)?;
          config.resolve_api_key(&store);
          let (message, _) = ws_commitgen::generate_with_status(&config, &instructions, &diff, || false)?;
          let outcome = ws_git::commit(&folder, &files, &message.summary, &message.description)?;
          return Ok((message.summary, outcome.warning));
        }
        // The files are read first, so that edits made while the message is written are not committed under it.
        let commit = ws_git::prepare_branch_commit(&folder, &branch, &files)?;
        // Reading the key starts a system program, so it happens here, off the interface thread.
        config.resolve_api_key(&store);
        let (message, _) = ws_commitgen::generate_with_status(&config, &instructions, &commit.diff, || false)?;
        commit.publish(&folder, &message.summary, &message.description)?;
        Ok((message.summary, None))
      },
      move |this, (summary, warning), window, cx| {
        window.push_notification(Notification::success(format!("Committed to {}: {summary}", target.name)), cx);
        if let Some(warning) = warning {
          window.push_notification(crate::failure(warning), cx);
        }
        chat.update(cx, |chat, cx| {
          chat.set_branch(target.clone(), cx);
          // A message sent meanwhile put the conversation back to work, and its new changes are not on the branch.
          if after == After::Wait && !chat.conversation.working {
            chat.set_status(Status::Branched, cx);
          }
        });
        this.refresh_job_status(&project, cx);
        if after == After::Merge {
          this.merge_conversation(chat, target, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Asks before the work of a finished conversation is merged, and does it once the user confirms. Changes that are not committed
  /// yet are offered in the same dialog.
  pub(super) fn ask_to_merge(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    if !chat.read(cx).conversation.mergeable() {
      window.push_notification(Notification::info("Mark the conversation as done before you merge its work."), cx);
      return;
    }
    self.plan_work(
      chat,
      |this, chat, plan, window, cx| {
        let target = WorkBranch { name: plan.branch.clone(), base: plan.base.clone(), merged: false };
        // The conversation's branch may also have been merged elsewhere, which only has to be noted.
        let known = chat.read(cx).conversation.open_branch().is_some_and(|open| open.name == target.name);
        if !plan.offers.is_empty() {
          this.confirm_branch(chat, plan, After::Merge, window, cx);
        } else if plan.commits > 0 || known {
          this.review_merge(chat, target, window, cx);
        } else {
          let said = format!("There is nothing to merge: {} has all of this work and no file is uncommitted.", target.base);
          window.push_notification(Notification::info(said), cx);
        }
      },
      window,
      cx,
    );
  }

  /// Checks that a branch merges without conflicts, then asks for the merge.
  fn review_merge(&mut self, chat: Entity<Chat>, target: WorkBranch, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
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
        Err(format!("{branch} conflicts with {base} in {}{more}. Bring {branch} up to date with {base}, then merge it again.", files.join(", ")))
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
      alert.centered_modal().title(title.clone()).description(description.clone()).confirm().ok_text("Merge").on_ok(move |_, window, cx| {
        workspace.update(cx, |this, cx| this.merge_conversation(chat.clone(), target.clone(), window, cx));
        true
      })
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
