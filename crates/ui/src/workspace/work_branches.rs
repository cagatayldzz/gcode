//! The branch of a conversation, from its first commit to the merge. Every conversation has a branch of its own, whose name (after the
//! project) is kept for it from the start. When a turn ends its work is committed there, unless the preference `branch_after_turn` is
//! off. The user approves changed code once: what is left is committed, the branch is merged into its base as
//! a single commit, and the conversation is done by itself. A dialog asks only about files that cannot be told apart from the work
//! of others or may hold a secret.

use super::commit_box::commit_key_store;
use super::*;
use crate::chat::Chat;
use std::collections::HashSet;
use ws_commitgen::DEFAULT_INSTRUCTIONS;
use ws_conversation::WorkBranch;
use ws_git::Part;

/// One changed file the dialog offers to commit.
struct Offer {
  /// Relative to the repository.
  path: PathBuf,
  /// Where a renamed file was before, which is committed along with it.
  from: Option<PathBuf>,
  /// It is committed as it is in the folder, not only with the conversation's own lines.
  whole: bool,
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
  /// The files (absolute) and changes this is about. Those without an offer need no commit.
  files: Vec<PathBuf>,
  parts: Vec<Part>,
  root: PathBuf,
}

/// What of a plan is committed.
struct Chosen {
  whole: Vec<PathBuf>,
  parts: Vec<Part>,
  /// The files (absolute) that wait no longer after it.
  settled: Vec<PathBuf>,
}

/// What a commit message is written with: the generator's settings, its instructions and the message used without it.
struct MessageWriter {
  config: ws_commitgen::Config,
  instructions: String,
  title: String,
}

impl MessageWriter {
  /// The summary and description for these changes. Without a key, or when the service fails, the conversation's title says what the
  /// work is, since a commit nobody waits for should not depend on a service.
  fn write(mut self, store: &impl ws_hosting::TokenStore, diff: &str) -> (String, String) {
    if self.config.needs_api_key() {
      return (self.title, String::new());
    }
    // Reading the key starts a system program, so this belongs off the interface thread.
    self.config.resolve_api_key(store);
    match ws_commitgen::generate_with_status(&self.config, &self.instructions, diff, || false) {
      Ok((message, _)) => (message.summary, message.description),
      Err(error) => {
        ws_activity::error("git", || format!("no commit message was generated, the title is used: {error}"));
        (self.title, String::new())
      }
    }
  }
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
  /// Nothing: the user looked through the files of a turn, and the work still needs their approval.
  Wait,
  /// The branch is merged at once: the user asked for both together.
  Merge,
  /// The status stays as it is: the end of a turn made the commit, and new code still needs the user's approval.
  Stay,
}

/// The list of changed files in the dialog, with a box to tick for each.
struct FileChoice {
  offers: Vec<Offer>,
}

/// What the ticked files of a plan put on the branch.
fn chosen_of(offers: &[Offer], files: &[PathBuf], parts: &[Part], root: &Path) -> Chosen {
  let left: HashSet<PathBuf> = offers.iter().filter(|offer| !offer.chosen).map(|offer| offer.path.clone()).collect();
  let left_places: HashSet<PathBuf> = left.iter().map(|path| settled(&root.join(path))).collect();
  let whole = offers.iter().filter(|offer| offer.chosen && offer.whole).flat_map(|offer| [Some(offer.path.clone()), offer.from.clone()]);
  Chosen {
    whole: whole.flatten().collect(),
    parts: parts.iter().filter(|part| !left.contains(&part.file)).cloned().collect(),
    settled: files.iter().filter(|file| !left_places.contains(&settled(file))).cloned().collect(),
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

/// Reads what the conversation has to commit. `parts` are the changes known to be its own; the rest of `files` (absolute) can only be
/// taken whole, as can those in `unclear`. `others` are the files other unmerged conversations of the same folder changed.
fn plan_branch(
  folder: &Path,
  names: BranchNames,
  files: Vec<PathBuf>,
  parts: Vec<Part>,
  unclear: &[PathBuf],
  others: &[PathBuf],
) -> Result<BranchPlan, String> {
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
  let own: HashSet<PathBuf> = files.iter().map(|path| settled(path)).collect();
  let others: HashSet<PathBuf> = others.iter().map(|path| settled(path)).collect();
  // The branch the folder shows takes an ordinary commit, which knows whole files only.
  let in_parts = branch != current;
  let unclear: HashSet<PathBuf> = unclear.iter().map(|path| settled(path)).collect();
  let known: Vec<Part> = parts.iter().filter(|part| in_parts && !unclear.contains(&settled(&root.join(&part.file)))).cloned().collect();
  let work = if known.is_empty() { None } else { Some(ws_git::prepare_work_commit(folder, &branch, &known, &[])?) };
  let (exact, tangled, diff) = work.map_or_else(Default::default, |work| {
    let tangled: HashSet<PathBuf> = work.tangled.into_iter().collect();
    (work.files, tangled, work.commit.map(|commit| commit.diff).unwrap_or_default())
  });
  let in_part: HashSet<&PathBuf> = known.iter().map(|part| &part.file).filter(|file| !tangled.contains(*file)).collect();
  let mut whole = summary.changes;
  whole.retain(|change| !in_part.contains(&change.path) && (tangled.contains(&change.path) || own.contains(&settled(&root.join(&change.path)))));
  // The folder still shows what was committed to a branch that is not checked out, and that needs no second commit.
  if exists && in_parts {
    let missing = ws_git::missing_on_branch(folder, &branch, &whole.iter().map(|change| change.path.clone()).collect::<Vec<_>>())?;
    whole.retain(|change| missing.contains(&change.path));
  }
  // The same check as before a commit message is asked for; it reads the kind and the place, never the value.
  let secrets =
    |diff: &str| -> HashSet<PathBuf> { ws_commitgen::scan_diff(diff).into_iter().filter_map(|finding| finding.file).map(PathBuf::from).collect() };
  let mut findings = secrets(&diff);
  if !whole.is_empty() {
    findings.extend(secrets(&ws_git::diff_files(folder, &whole.iter().map(|change| change.path.clone()).collect::<Vec<_>>())?));
  }
  let secret = |path: &PathBuf| findings.contains(path).then_some("May contain a key, token or password");
  let mut offers: Vec<Offer> =
    exact.into_iter().map(|path| Offer { notes: secret(&path).into_iter().collect(), path, from: None, whole: false, chosen: true }).collect();
  offers.extend(whole.into_iter().map(|change| {
    let shared = if tangled.contains(&change.path) {
      Some("Builds on unmerged work of others, which would be committed along with it")
    } else {
      others.contains(&settled(&root.join(&change.path))).then_some("Holds changes of another conversation, which would be committed too")
    };
    Offer { notes: [shared, secret(&change.path)].into_iter().flatten().collect(), path: change.path, from: change.from, whole: true, chosen: true }
  }));
  Ok(BranchPlan { branch, base, offers, commits, files, parts, root })
}

/// How much of a conversation's title fits the first line of a commit message.
const TITLE_LENGTH: usize = 72;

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

  /// Asks for the name of a conversation's branch.
  pub(super) fn ask_branch_name(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let initial = chat.read(cx).conversation.own_branch().unwrap_or_default().to_owned();
    self.ask_name("Edit branch", "Branch name", "Press Enter to use this branch for the work of this thread.", &initial, window, cx, {
      move |this, name, window, cx| this.apply_branch_name(&chat, name.trim(), window, cx)
    });
  }

  /// Names a conversation's branch: renames it in Git when it has commits already, else only keeps the name for the first one.
  fn apply_branch_name(&mut self, chat: &Entity<Chat>, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    if conversation.own_branch() == Some(name) {
      return Ok(());
    }
    // A turn may have begun while the dialog was open, and conflicts are being worked on under the old name.
    if conversation.working || self.branch_jobs.contains_key(&conversation.id) || self.branch_conflicts.contains_key(&conversation.id) {
      return Err("Wait until the work on this branch has finished.".into());
    }
    let (folder, project) = (conversation.folder.clone(), conversation.project.clone());
    let open = conversation.open_branch().map(|branch| branch.name.clone());
    // Work of two conversations, or of somebody else, must not land on one branch.
    let entries = ws_git::branch_entries(&folder)?;
    if self.taken_branches(cx).iter().any(|taken| taken == name) || entries.iter().any(|entry| entry.name == name) {
      return Err(format!("A branch named {name} already exists."));
    }
    ws_git::check_new_branch(&folder, name)?;
    if let Some(open) = open.filter(|open| ws_git::has_branch(&folder, open)) {
      ws_git::rename_branch(&folder, &open, name)?;
    }
    chat.update(cx, |chat, cx| chat.name_branch(name, cx));
    self.refresh_job_status(&project, cx);
    window.push_notification(Notification::success(format!("This thread's work goes to {name}.")), cx);
    Ok(())
  }

  /// Whether a job on the repository can start for this conversation; says why when it cannot.
  pub(super) fn can_change_branch(&self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
  pub(super) fn run_branch_job<T: Send + 'static>(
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
        // What follows says so again when it goes on with a merge; after a failure or a question the work waits for approval as before.
        if let Some(chat) = this.chats.iter().find(|chat| chat.read(cx).conversation.id == key) {
          chat.update(cx, |chat, cx| chat.set_merging(false, cx));
        }
        match result {
          Ok(result) => done(this, result, window, cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
        cx.notify();
      });
    });
    self.branch_jobs.insert(id, job);
    // The lists show a merge that begins.
    cx.notify();
  }

  /// Asks which files of a turn to commit when they could not be committed by themselves.
  fn review_turn(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    self.plan_work(
      chat,
      |this, chat, plan, window, cx| {
        if plan.offers.is_empty() {
          window.push_notification(Notification::info(format!("{} has all of this work already.", plan.branch)), cx);
        } else {
          this.confirm_branch(chat, plan, After::Wait, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Commits what the last turns of a conversation changed to its branch, unless the user turned that off. Nobody waits for it, so it
  /// stays quiet while the conversation or its branch is busy: the changes are kept, and the end of the next turn takes them.
  pub(super) fn branch_turn(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.settings.read(cx).preferences.branch_after_turn {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    if conversation.working || !conversation.waiting.is_empty() || self.branch_jobs.contains_key(&conversation.id) {
      return;
    }
    // Outside a repository there is no branch, which is no failure of the turn.
    if conversation.loose_files().is_empty() || ws_git::repository_root(&conversation.folder).is_err() {
      return;
    }
    self.plan_work(
      chat,
      |this, chat, plan, window, cx| {
        // A message sent meanwhile started another turn, whose end commits these changes too.
        if chat.read(cx).conversation.working {
          return;
        }
        if plan.offers.is_empty() {
          // The branch has all of it already, or the changes were taken back.
          chat.update(cx, |chat, cx| chat.place(&plan.files, &plan.parts, cx));
        } else if plan.offers.iter().any(|offer| !offer.notes.is_empty()) {
          // Without the doubtful files the commit would be incomplete, so the user decides about all of them.
          this.offer_turn_review(chat, &plan.branch, window, cx);
        } else {
          this.commit_plan(chat, plan, After::Stay, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Commits everything a plan offers.
  fn commit_plan(&mut self, chat: Entity<Chat>, plan: BranchPlan, after: After, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = chosen_of(&plan.offers, &plan.files, &plan.parts, &plan.root);
    let target = WorkBranch { name: plan.branch, base: plan.base, merged: false };
    self.commit_to_branch(chat, target, chosen, after, window, cx);
  }

  /// Says that a turn was not committed by itself, with a button for the dialog that shows its files. A dialog opened unasked would
  /// take the keys from whatever the user is typing.
  fn offer_turn_review(&self, chat: Entity<Chat>, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
    let title = chat.read(cx).conversation.title.clone();
    let said = format!("\"{title}\" was not committed to {branch}: some files may hold a secret or the work of another conversation.");
    let (workspace, chat) = (cx.entity().downgrade(), chat.downgrade());
    // As content the button sits under the message instead of squeezing it.
    let notification = Notification::warning(said).autohide(false).content(move |_, _, cx| {
      let (workspace, chat) = (workspace.clone(), chat.clone());
      h_flex()
        .pt_2()
        .child(Button::new("review-turn-files").label("Review files").small().primary().on_click(cx.listener(move |this, _, window, cx| {
          this.dismiss(window, cx);
          // The conversation may have been deleted while the notification stood there.
          let Some(chat) = chat.upgrade() else { return };
          let _ = workspace.update(cx, |workspace, cx| workspace.review_turn(chat, window, cx));
        })))
        .into_any_element()
    });
    window.push_notification(notification, cx);
  }

  /// Reads in the background what the conversation has to commit and where to, and hands it to `done`.
  fn plan_work(
    &mut self,
    chat: Entity<Chat>,
    done: impl FnOnce(&mut Self, Entity<Chat>, BranchPlan, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let (parts, unclear) = (chat.read(cx).turn_parts.pending(), chat.read(cx).unclear.clone());
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let files = conversation.loose_files();
    let names = BranchNames {
      open: conversation.open_branch().cloned(),
      kept: conversation.branch_name.clone(),
      code: self.branch_code(&project),
      taken: self.taken_branches(cx),
    };
    // The user is told when a file that is committed whole also holds the work of another conversation.
    let others: Vec<PathBuf> = self
      .chats
      .iter()
      .map(|other| &other.read(cx).conversation)
      .filter(|other| other.id != id && other.folder == folder && !other.archived && (other.unmerged() || other.working))
      .flat_map(|other| other.own_files())
      .collect();
    self.run_branch_job(
      id,
      move || plan_branch(&folder, names, files, parts, &unclear, &others),
      move |this, plan, window, cx| done(this, chat, plan, window, cx),
      window,
      cx,
    );
  }

  /// The dialog before work is committed to a branch, and with `After::Merge` also merged.
  fn confirm_branch(&mut self, chat: Entity<Chat>, plan: BranchPlan, after: After, window: &mut Window, cx: &mut Context<Self>) {
    let BranchPlan { branch, base, offers, commits, files: asked, parts, root } = plan;
    let sent = if self.settings.read(cx).commitgen.needs_api_key() {
      "with the conversation's title as message."
    } else {
      "with a generated message; their changes are sent to your commit message service."
    };
    let (title, description, action) = match after {
      After::Wait | After::Stay => (
        format!("Commit this work to {branch}?"),
        format!("The ticked files are committed to {branch} {sent} {base} gets nothing until you merge."),
        "Commit to branch",
      ),
      After::Merge => {
        // Commits that are there already go along, whoever made them.
        let along = if commits > 0 { format!(" {} already on {branch} will be merged too.", counted(commits, "commit")) } else { String::new() };
        (
          format!("Merge this work into {base}?"),
          format!("The ticked files are committed to {branch} {sent} Then {branch} is merged into {base} as one commit.{along} Nothing is pushed."),
          "Merge",
        )
      }
    };
    let (title, description) = (SharedString::from(title), SharedString::from(description));
    let files = cx.new(|_| FileChoice { offers });
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, files, branch, base) = (workspace.clone(), chat.clone(), files.clone(), branch.clone(), base.clone());
      let (asked, parts, root) = (asked.clone(), parts.clone(), root.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).child(files.clone()).confirm().ok_text(action).on_ok(
        move |_, window, cx| {
          let offers = &files.read(cx).offers;
          let nothing = !offers.iter().any(|offer| offer.chosen);
          let chosen = chosen_of(offers, &asked, &parts, &root);
          let target = WorkBranch { name: branch.clone(), base: base.clone(), merged: false };
          // What is on the branch already can be merged without another commit.
          if nothing && after == After::Merge && commits > 0 {
            workspace.update(cx, |this, cx| this.merge_conversation(chat.clone(), target, window, cx));
            return true;
          }
          // The dialog stays open until there is something to commit.
          if nothing {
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
  fn commit_to_branch(&mut self, chat: Entity<Chat>, target: WorkBranch, chosen: Chosen, after: After, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    if after == After::Merge {
      chat.update(cx, |chat, cx| chat.set_merging(true, cx));
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let store = commit_key_store(cx);
    let title = conversation.title.chars().take(TITLE_LENGTH).collect::<String>().trim().to_owned();
    let writer = {
      let model = self.settings.read(cx);
      MessageWriter {
        config: model.commitgen.clone(),
        instructions: model.preferences.commit_instructions.clone().unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string()),
        title: if title.is_empty() { format!("Work on {}", target.name) } else { title },
      }
    };
    // Only somebody who asked for the commit waits for it.
    if after != After::Stay {
      window.push_notification(Notification::info(format!("Committing to {}…", target.name)), cx);
    }
    let branch = target.name.clone();
    let Chosen { whole, parts, settled } = chosen;
    let committed = parts.clone();
    self.run_branch_job(
      id,
      move || {
        // The branch the folder shows takes an ordinary commit, which also keeps the folder in step with it.
        if ws_git::checked_out_branch(&folder).as_deref() == Some(branch.as_str()) {
          let (summary, description) = writer.write(&store, &ws_git::diff_files(&folder, &whole)?);
          let outcome = ws_git::commit(&folder, &whole, &summary, &description)?;
          return Ok((summary, outcome.warning));
        }
        // The files are read first, so that edits made while the message is written are not committed under it.
        let commit = ws_git::prepare_work_commit(&folder, &branch, &parts, &whole)?.commit.ok_or("The changes are on the branch already.")?;
        let (summary, description) = writer.write(&store, &commit.diff);
        commit.publish(&folder, &summary, &description)?;
        Ok((summary, None))
      },
      move |this, (summary, warning), window, cx| {
        window.push_notification(Notification::success(format!("Committed to {}: {summary}", target.name)), cx);
        if let Some(warning) = warning {
          window.push_notification(crate::failure(warning), cx);
        }
        chat.update(cx, |chat, cx| {
          chat.place(&settled, &committed, cx);
          chat.set_branch(target.clone(), cx);
        });
        this.refresh_job_status(&project, cx);
        match after {
          After::Merge => this.merge_conversation(chat, target, window, cx),
          // A turn that ended while the message was written found the branch busy.
          After::Stay => this.branch_turn(chat, window, cx),
          After::Wait => {}
        }
      },
      window,
      cx,
    );
  }

  /// The user approves the work of a conversation, which merges it. Nothing more has to be confirmed; a dialog asks only about uncommitted files
  /// that may hold a secret or the work of others.
  pub(super) fn ask_to_merge(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    if !conversation.mergeable() {
      window.push_notification(Notification::info("This conversation has no work to merge."), cx);
      return;
    }
    // Without a repository there is nothing to merge into, and the user's approval is all it takes.
    if ws_git::repository_root(&conversation.folder).is_err() {
      chat.update(cx, |chat, cx| chat.settle(cx));
      return;
    }
    chat.update(cx, |chat, cx| chat.set_merging(true, cx));
    self.plan_work(
      chat,
      |this, chat, plan, window, cx| {
        let known = chat.read(cx).conversation.open_branch().is_some_and(|open| open.name == plan.branch);
        if plan.offers.iter().any(|offer| !offer.notes.is_empty()) {
          this.confirm_branch(chat, plan, After::Merge, window, cx);
        } else if !plan.offers.is_empty() {
          this.commit_plan(chat, plan, After::Merge, window, cx);
        } else if plan.commits > 0 || known {
          this.merge_conversation(chat, WorkBranch { name: plan.branch, base: plan.base, merged: false }, window, cx);
        } else {
          window.push_notification(Notification::info(format!("{} has all of this work already.", plan.base)), cx);
          chat.update(cx, |chat, cx| chat.settle(cx));
        }
      },
      window,
      cx,
    );
  }

  /// Merges the branch as one commit, after which the conversation is done. With conflicts nothing is merged and the assistant
  /// combines the two sides first.
  fn merge_conversation(&mut self, chat: Entity<Chat>, target: WorkBranch, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_merging(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let (branch, base) = (target.name.clone(), target.base.clone());
    self.run_branch_job(
      id,
      move || {
        // The commit just made may be what conflicts, so this is looked at here even after a dialog.
        if !ws_git::review_branch(&folder, &branch, &base)?.conflicts.is_empty() {
          return Ok(None);
        }
        ws_git::merge_work_branch(&folder, &branch, &base).map(Some)
      },
      move |this, merge, window, cx| {
        let Some(merge) = merge else { return this.resolve_conflicts(chat, target, window, cx) };
        let mut said = format!("Merged {} into {}.", target.name, target.base);
        if !merge.kept.is_empty() {
          said.push_str(&format!(" {} with newer edits stay uncommitted.", counted(merge.kept.len(), "file")));
        }
        window.push_notification(Notification::success(said), cx);
        if let Some(warning) = merge.warning {
          window.push_notification(crate::failure(warning), cx);
        }
        chat.update(cx, |chat, cx| {
          chat.set_branch(target, cx);
          chat.settle(cx);
        });
        this.settle_job(&project, cx);
      },
      window,
      cx,
    );
  }
}
