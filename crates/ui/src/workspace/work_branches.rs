//! The branch of a conversation, from its first commit to the merge. The app gives no conversation a branch by itself: the user
//! creates it from the Git actions, and without one nothing is committed. With the preference `branch_after_turn` the work of a
//! turn is committed there when it ends. Committed work leaves the folder, which goes on showing the base, until the next message of the conversation. With `merge_after_turn` the commit is pushed, its pull request opened and merged without being asked. Otherwise the user
//! approves twice. First the changed code: what is left is committed, the branch is pushed to `origin` and a pull
//! request is opened once the user confirms it in a dialog, which can link an issue or work item. Then the pull request, which the hosting service merges into the base. The app never commits to the local base.
//! A dialog asks only about files that cannot be told apart from the work of others or may hold a secret.

use super::commit_agent::Generator;
use super::commit_box::commit_key_store;
use super::*;
use crate::pull_request::PullRequestTarget;
use crate::strings::{tr, trf, trn};
use crate::{chat::Chat, components::PICKER_WIDTH, connections::credentials_for_repository};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use ws_conversation::{Status, WorkBranch};
use ws_git::Part;

// The same approval asked for by a paired phone.
mod remote;

/// Asked right before a commit is published; a refusal leaves the branch as it was.
type Verify = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// The warning of a file that is never committed without the user.
const SECRET: &str = "May contain a key, token or password";

/// How often in a row the assistant is asked by itself to fix conflicts before the user is.
const AUTOMATIC_FIXES: u8 = 3;

/// How the pull request of a pushed branch is opened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
  /// After the user has confirmed it in a dialog.
  Ask,
  /// Without asking, for an approval given on a phone.
  Open,
  /// Without asking, and merged right after, for work that merges by itself.
  Merge,
}

/// What the background read of a pushed branch found.
enum Found {
  /// The number of its pull request, which is open now.
  Open(u64),
  /// The request still to be confirmed.
  Draft(Box<PullRequestTarget>),
}

/// How asking for the merge of a pull request ended, when nothing went wrong on the way.
enum MergeOutcome {
  /// The pull request is in its base; with the commit of the work that went in.
  Merged(String),
  /// The branch conflicts with its base.
  Conflicts,
  /// The merge was not asked for, since these checks failed.
  ChecksFailed(Vec<String>),
}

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

/// What a commit message is written with: the generator. It deliberately knows nothing of the conversation, so that no title or
/// message of the user's can become text of the repository.
pub(super) struct MessageWriter {
  generator: Generator,
  /// A token limit is reached, so no model is asked.
  limited: bool,
}

impl MessageWriter {
  /// A writer with the settings the generator was made from.
  pub(super) fn new(generator: Generator) -> Self {
    Self { generator, limited: false }
  }

  /// The same writer, which refuses when `limited`.
  pub(super) fn unless(self, limited: bool) -> Self {
    Self { limited, ..self }
  }

  /// The summary and description for these changes. Without a key, or when the service or agent fails, there is no message and
  /// the caller commits nothing: a stand-in such as a list of files must never reach the history.
  pub(super) fn write(self, store: &impl ws_hosting::TokenStore, diff: &str) -> Result<(String, String), String> {
    // Say what is missing before anything is asked, so that the user knows where to fix it.
    if self.limited {
      return Err(tr("spendingNoCommit").to_string());
    }
    let generated = match self.generator.needs_api_key() {
      true => Err(tr("commitBoxAddApiKey").to_string()),
      // This reads the key or runs the agent, so it belongs off the interface thread.
      false => self.generator.generate(store, diff, &Default::default()),
    };
    match generated {
      Ok((message, _)) => Ok((message.summary, message.description)),
      // The reason goes to the user with what it means for their work.
      Err(error) => Err(trf("branchesNoMessage", &[&error])),
    }
  }
}

/// What decides which branch the work of a conversation goes to.
struct BranchNames {
  /// Its branch that still waits to be merged.
  open: Option<WorkBranch>,
  /// The name the user gave its branch, unless that branch was merged.
  kept: Option<String>,
  /// The user chose that name, so the branch may be there already, still without a commit.
  named: bool,
  /// Without a branch of its own the work may go to the one that is checked out: the user asked to push it there.
  or_current: bool,
}

/// What follows once the work is committed to its branch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
  /// Nothing: the user looked through the files of a turn, and the work still needs their approval.
  Wait,
  /// The branch is pushed at once: the user asked for both together.
  Push,
  /// The status stays as it is: the end of a turn made the commit, and new code still needs the user's approval.
  Stay,
  /// The branch is pushed and its pull request merged at once: the user switched that on for every turn.
  Merge,
  /// The checked-out branch took the commit and is pushed as it is: no branch of the conversation and no pull request.
  Direct,
}

/// How many files the dialog shows before its list scrolls.
const SHOWN_OFFERS: usize = 10;

/// The list of changed files in the dialog, with a box to tick for each.
struct FileChoice {
  offers: Vec<Offer>,
  scroll: UniformListScrollHandle,
}

// The ticks are the only state of the list.
impl FileChoice {
  /// A list with the files that carry a warning first, so that they are seen without scrolling.
  fn new(mut offers: Vec<Offer>) -> Self {
    // The sort is stable: otherwise the files keep the order Git gave them.
    offers.sort_by_key(|offer| offer.notes.is_empty());
    Self { offers, scroll: UniformListScrollHandle::new() }
  }

  /// Ticks or unticks the file at `path`.
  fn toggle(&mut self, path: &Path, cx: &mut Context<Self>) {
    if let Some(offer) = self.offers.iter_mut().find(|offer| offer.path == path) {
      offer.chosen = !offer.chosen;
    }
    cx.notify();
  }

  /// Ticks every file, or none when all are ticked already.
  fn toggle_all(&mut self, cx: &mut Context<Self>) {
    let chosen = !self.offers.iter().all(|offer| offer.chosen);
    for offer in &mut self.offers {
      offer.chosen = chosen;
    }
    cx.notify();
  }

  /// One file on one line: its box, icon and name, then its folder, which gives way first. The whole row ticks it.
  fn row(offer: &Offer, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let warning = cx.theme().warning;
    let whole = SharedString::from(offer.path.display().to_string());
    let name = offer.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = offer.path.parent().map(|parent| parent.display().to_string()).unwrap_or_default();
    let (boxed, clicked) = (offer.path.clone(), offer.path.clone());
    h_flex()
      .id(SharedString::from(format!("branch-row-{whole}")))
      .w_full()
      .h_8()
      .px_3()
      .gap_2()
      .items_center()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(Checkbox::new(SharedString::from(format!("branch-file-{whole}"))).checked(offer.chosen).accessibility_label(whole.clone()).on_click(
        cx.listener(move |this, _: &bool, _, cx| {
          // The row under the box would untick it again.
          cx.stop_propagation();
          this.toggle(&boxed, cx);
        }),
      ))
      .child(crate::file_icons::render(&offer.path, cx))
      .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name))
      // The end of a folder tells files apart, so a long one loses its start.
      .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_color(muted).child(folder))
      .children((!offer.notes.is_empty()).then(|| Icon::new(IconName::TriangleAlert).size_3p5().flex_none().text_color(warning)))
      .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
      .on_click(cx.listener(move |this, _, _, cx| this.toggle(&clicked, cx)))
      .into_any_element()
  }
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
  /// The count with the box for all files, the rows, and under them what to look out for.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let (warning, border) = (cx.theme().warning, cx.theme().border);
    let count = self.offers.len();
    let chosen = self.offers.iter().filter(|offer| offer.chosen).count();
    let heading = h_flex()
      .h_8()
      .px_3()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(border)
      .child(
        Checkbox::new("branch-files-all")
          .checked(chosen == count)
          .accessibility_label(tr("sideDiffIncludeAll"))
          .on_click(cx.listener(|this, _: &bool, _, cx| this.toggle_all(cx))),
      )
      .child(div().font_weight(FontWeight::SEMIBOLD).child(trf("branchesSelectedFiles", &[&chosen, &count])));
    // Only the rows in sight are built, since a command can change thousands of files. Rows are `h_8`, two rems.
    let rows = uniform_list(
      "branch-files",
      count,
      cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
        this.offers.get(range).unwrap_or_default().iter().map(|offer| Self::row(offer, cx)).collect()
      }),
    )
    .track_scroll(&self.scroll)
    .size_full();
    let scrollbar =
      Scrollbar::new(&self.scroll).id("branch-files-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout();
    let list = div().relative().w_full().h(rems(2. * count.min(SHOWN_OFFERS) as f32)).child(rows).child(div().absolute().inset_0().child(scrollbar));
    // Each warning is said once, with how many files it is about; their rows carry its sign.
    let mut notes: Vec<(&'static str, usize)> = Vec::new();
    for note in self.offers.iter().flat_map(|offer| &offer.notes) {
      match notes.iter_mut().find(|(said, _)| said == note) {
        Some((_, files)) => *files += 1,
        None => notes.push((note, 1)),
      }
    }
    let notes = notes.into_iter().map(|(note, files)| {
      h_flex()
        .gap_2()
        .items_start()
        .text_xs()
        .text_color(warning)
        .child(Icon::new(IconName::TriangleAlert).size_3p5().flex_none())
        .child(div().flex_1().min_w_0().child(format!("{} · {}", tr(note), trn(files, "commonFile2", "commonFiles"))))
    });
    v_flex().gap_2().child(v_flex().border_1().border_color(border).rounded_md().overflow_hidden().child(heading).child(list)).children(notes)
  }
}

/// A path that can be compared with another one: without links in it, also when the file itself is gone.
pub(super) fn settled(path: &Path) -> PathBuf {
  let resolved = path.canonicalize().ok().or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)));
  resolved.unwrap_or_else(|| path.to_owned())
}

/// Removes the local branch the app made for a conversation once its work is merged. A name the user chose is theirs to keep.
fn clean_up(folder: &Path, branch: &WorkBranch, named: bool) {
  if !named {
    if let Err(error) = ws_git::delete_merged_branch(folder, &branch.name, &branch.base) {
      ws_activity::error("git", || format!("the merged branch {} was kept: {error}", branch.name));
    }
  }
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
  let BranchNames { open, kept, named, or_current } = names;
  let current = ws_git::checked_out_branch(folder).ok_or(tr("commonOpenGit"))?;
  // Further work goes on top of the branch that still waits, unless somebody removed it.
  let open = open.filter(|open| ws_git::has_branch(folder, &open.name));
  // The branch made for a chosen name is this conversation's own while it has no commit; it starts from where the work does.
  let reserved = kept.as_ref().filter(|name| named && open.is_none() && ws_git::is_empty_branch(folder, name));
  if let Some(name) = reserved {
    ws_git::place_empty_branch(folder, name)?;
  }
  let reserved = reserved.cloned();
  let target = match (open, reserved.or_else(|| kept.filter(|name| !ws_git::has_branch(folder, name)))) {
    (Some(open), _) => Some((open.name, open.base)),
    (None, Some(kept)) => Some((kept, current.clone())),
    // Never named, merged, or somebody made a branch of that name meanwhile.
    (None, None) => None,
  };
  // Without a branch of its own it is only asked whether there is anything that would need one.
  let missing_branch = target.is_none();
  let (branch, base) = target.unwrap_or_else(|| (current.clone(), current.clone()));
  let summary = ws_git::summary(folder).ok_or(tr("branchesChangesProject"))?;
  if !summary.is_known() {
    return Err(tr("branchesChangesProjectFailed").into());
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
  let secret = |path: &PathBuf| findings.contains(path).then_some(SECRET);
  let mut offers: Vec<Offer> =
    exact.into_iter().map(|path| Offer { notes: secret(&path).into_iter().collect(), path, from: None, whole: false, chosen: true }).collect();
  offers.extend(whole.into_iter().map(|change| {
    let shared = if tangled.contains(&change.path) {
      Some(tr("branchesBuildsUnmerged"))
    } else {
      others.contains(&settled(&root.join(&change.path))).then_some(tr("branchesHoldsChanges"))
    };
    Offer { notes: [shared, secret(&change.path)].into_iter().flatten().collect(), path: change.path, from: change.from, whole: true, chosen: true }
  }));
  // No branch is made up for work that waits: the user creates it first.
  if missing_branch && !or_current && !offers.is_empty() {
    return Err(tr("branchesCreateFirst").into());
  }
  Ok(BranchPlan { branch, base, offers, commits, files, parts, root })
}

/// Links the branch that is about to be pushed for the first time to the issue its conversation was started from.
fn link_branch(accounts: &ws_hosting::Accounts, folder: &Path, items: &[ws_conversation::Item], branch: &str, base: &str) -> Result<(), String> {
  // A conversation of no issue, or a branch the remote has already, has nothing to link.
  let Some(commit) = ws_git::unpushed_fork_point(folder, branch, base) else { return Ok(()) };
  let Ok((connection, repository)) = repository_of(accounts, folder) else { return Ok(()) };
  let name = format!("{}/{}", repository.namespace, repository.name);
  let Some(issue) = ws_conversation::linked_issue(items, &name) else { return Ok(()) };
  ws_hosting::link_issue_branch(&connection, &repository, issue, branch, &commit)
    .map_err(|error| trf("issueStagesNotLinked", &[&branch, &issue, &error]))
}

/// The connected account that serves the repository's `origin`, with the repository there. Reads the Keychain, so call it off the
/// interface thread.
pub(super) fn repository_of(accounts: &ws_hosting::Accounts, folder: &Path) -> Result<(ws_hosting::Connection, ws_hosting::RepoRef), String> {
  let url = ws_git::remote_url(folder).ok_or(tr("branchesRepositoryNo"))?;
  accounts.for_remote(&url, &accounts.keychain()).ok_or_else(|| tr("branchesNoConnected").into())
}

/// How often coming back to the window asks the remote about pushed branches.
const MERGE_CHECK_INTERVAL: Duration = Duration::from_secs(60);

impl Workspace {
  /// The branch names of every conversation, so that no two get the same one.
  pub(super) fn taken_branches(&self, cx: &App) -> Vec<String> {
    let names = self.chats.iter().flat_map(|chat| {
      let conversation = &chat.read(cx).conversation;
      let named = conversation.branch_name.clone().filter(|_| conversation.branch_named);
      [conversation.branch.as_ref().map(|branch| branch.name.clone()), named]
    });
    names.flatten().collect()
  }

  /// Reads the branches of the open project off the interface thread and keeps them as the lists offer them.
  pub(super) fn reload_branches(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { (ws_git::branch_entries(&root).unwrap_or_default(), ws_git::checked_out_branch(&root)) }
    });
    cx.spawn(async move |this, cx| {
      let (mut entries, current) = work.await;
      let _ = this.update(cx, |this, cx| {
        // Another project may have been opened while this was reading.
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        let hidden = this.hidden_branches(&root, current.as_deref(), cx);
        entries.retain(|entry| entry.remote.is_some() || !hidden.contains(&entry.name));
        this.branches = entries;
        cx.notify();
      });
    })
    .detach();
  }

  /// The branches a turn was committed to that the lists leave out until the user approves the work: not those they named or
  /// have checked out, and none when merging needs no approval.
  pub(super) fn hidden_branches(&self, root: &Path, current: Option<&str>, cx: &App) -> HashSet<String> {
    if self.merges_by_itself(cx) {
      return HashSet::new();
    }
    self
      .chats
      .iter()
      .filter_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let branch = conversation.open_branch()?;
        let approved = branch.pushed || branch.pull_request.is_some() || conversation.branch_named;
        (conversation.project == root && !approved && branch.name != branch.base).then(|| branch.name.clone())
      })
      .filter(|name| current != Some(name.as_str()))
      .collect()
  }

  /// The code the branches of a project start with.
  pub(super) fn branch_code(&self, project: &Path) -> String {
    let entry = self.projects.projects.iter().find(|entry| entry.path == project);
    ws_git::project_code(&entry.map_or_else(|| Project::new(project.to_owned()).name(), Project::name))
  }

  /// Asks for the name of a conversation's branch.
  pub(super) fn ask_branch_name(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let initial = chat.read(cx).conversation.own_branch().unwrap_or_default().to_owned();
    // The same dialog creates the first branch and renames a later one.
    let title = if initial.is_empty() { tr("commonCreateBranch") } else { tr("workBranchesEditBranch") };
    let project = chat.read(cx).conversation.project.clone();
    let starred = self.projects.favorite_branches(&project).contains(&initial);
    // Stays unset until the checkbox is clicked: a typed name may be a branch that is starred already, which must keep its star.
    let choice: Rc<Cell<Option<bool>>> = Rc::default();
    let shown = choice.clone();
    let checkbox = move |_: &mut Window, _: &mut App| {
      let choice = shown.clone();
      let checkbox = Checkbox::new("thread-branch-favorite").label(tr("commonAddToFavorites")).checked(shown.get().unwrap_or(starred));
      Some(
        checkbox
          .on_click(move |checked, window, _| {
            choice.set(Some(*checked));
            window.refresh();
          })
          .into_any_element(),
      )
    };
    self.ask_name_with(title, tr("commonBranchName"), tr("branchesUsedForThread"), &initial.clone(), checkbox, window, cx, {
      move |this, name, window, cx| {
        let name = name.trim();
        this.apply_branch_name(&chat, name, window, cx)?;
        this.star_thread_branch(&project, &initial, name, choice.get(), cx);
        Ok(())
      }
    });
  }

  /// Keeps the star of a conversation's branch after it got the name `name`: what the user ticked (`choice`), else the star of
  /// the branch `old` when that one was renamed.
  fn star_thread_branch(&mut self, project: &Path, old: &str, name: &str, choice: Option<bool>, cx: &mut Context<Self>) {
    // A thread that moved to another branch leaves the old one where it was; only a renamed branch is gone.
    let renamed = !old.is_empty() && old != name && !ws_git::has_branch(project, old);
    // A renamed branch takes its star and its pin along.
    if renamed {
      self.projects.rename_branch_marks(project, old, name);
    }
    if let Some(wanted) = choice {
      self.projects.set_favorite_branch(project, name, wanted);
    }
    self.persist_projects(cx);
    cx.notify();
  }

  /// Names a conversation's branch: renames the one it has, else creates it at the checked-out commit without switching to it, so
  /// that the chosen name is in the branch lists at once.
  fn apply_branch_name(&mut self, chat: &Entity<Chat>, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    if conversation.own_branch() == Some(name) {
      return Ok(());
    }
    // A turn may have begun while the dialog was open.
    if conversation.working || self.branch_jobs.contains_key(&conversation.id) {
      return Err(tr("branchesWaitUntilWork").into());
    }
    let (folder, project) = (conversation.folder.clone(), conversation.project.clone());
    let open = conversation.open_branch().map(|branch| branch.name.clone());
    // The branch made for an earlier choice, which no work has reached yet.
    let made = conversation.branch_named && conversation.adopted_at.is_none();
    let reserved = conversation.branch_name.clone().filter(|name| made && ws_git::is_empty_branch(&folder, name));
    let adopted = conversation.adopted_at.is_some() && open.is_some();
    // A branch that is there already takes the work of this thread instead.
    if ws_git::branch_entries(&folder)?.iter().any(|entry| entry.name == name) {
      return self.ask_move(chat.clone(), name.to_string(), window, cx);
    }
    // Renaming would rename a branch that was there before this thread.
    if adopted {
      return Err(tr("branchesThreadWorks").into());
    }
    self.check_branch_name(&folder, name, cx)?;
    match open.or(reserved).filter(|old| ws_git::has_branch(&folder, old)) {
      Some(old) => ws_git::rename_branch(&folder, &old, name)?,
      // A repository without a commit has nothing to create it at; the first commit of the work creates it then.
      None if ws_git::has_commits(&folder) => ws_git::place_empty_branch(&folder, name)?,
      None => {}
    }
    chat.update(cx, |chat, cx| chat.name_branch(name, cx));
    self.refresh_job_status(&project, cx);
    window.push_notification(Notification::success(trf("branchesThreadsWork", &[&name])), cx);
    Ok(())
  }

  /// Whether a conversation in `folder` can be given this branch name: a valid one that no branch and no other conversation has.
  pub(super) fn check_branch_name(&self, folder: &Path, name: &str, cx: &App) -> Result<(), String> {
    // Work of two conversations, or of somebody else, must not land on one branch.
    let entries = ws_git::branch_entries(folder)?;
    if self.taken_branches(cx).iter().any(|taken| taken == name) || entries.iter().any(|entry| entry.name == name) {
      return Err(trf("commonBranchNamedName", &[&name]));
    }
    ws_git::check_new_branch(folder, name).map(drop)
  }

  /// Whether a job on the repository can start for this conversation; says why when it cannot.
  pub(super) fn can_change_branch(&self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let conversation = &chat.read(cx).conversation;
    let problem = if self.branch_jobs.contains_key(&conversation.id) {
      tr("branchesBranchConversation")
    } else if conversation.working || !conversation.waiting.is_empty() {
      tr("branchesWaitUntil")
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
    // What is told a phone as the latest failure is about work that is being tried again now.
    super::remote_tasks::clear_branch_problem(&id, cx);
    let key = id.clone();
    let job = cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.branch_jobs.remove(&key);
        // What follows says so again when it goes on with a push; after a failure or a question the work waits for approval as before.
        if let Some(chat) = this.chats.iter().find(|chat| chat.read(cx).conversation.id == key) {
          chat.update(cx, |chat, cx| chat.set_pushing(false, cx));
        }
        match result {
          Ok(result) => done(this, result, window, cx),
          Err(error) => this.branch_job_failure(&key, error, window, cx),
        }
        // A job may have committed, pushed, fetched or merged.
        this.check_bases(cx);
        cx.notify();
      });
    });
    self.branch_jobs.insert(id, job);
    // The lists show a push that begins.
    cx.notify();
  }

  /// Shows why a conversation's branch job failed. A login the host turned down, or the lack of one, is shown like a failed push
  /// from the Git panel: the account is marked and the notification offers to connect it again.
  pub(super) fn branch_job_failure(&mut self, id: &str, error: String, window: &mut Window, cx: &mut Context<Self>) {
    // Kept for a paired phone, which does not see the notifications of this computer.
    super::remote_tasks::note_branch_problem(id, error.clone(), cx);
    if !needs_reconnect(&error) {
      self.tell_chat(id, gpui_kit::component::notification::NotificationType::Error, error, window, cx);
      return;
    }
    // The conversation's folder may belong to another project than the one on screen.
    let folder = self.chats.iter().map(|chat| &chat.read(cx).conversation).find(|found| found.id == id).map(|found| found.folder.clone());
    let url = folder.and_then(|folder| ws_git::remote_url(&folder)).unwrap_or_default();
    if let Some(kind) = refusal_kind(&error) {
      self.flag_account_issue(&url, kind, cx);
    }
    let notification = self.remote_failure(error, &url, cx);
    self.tell_chat_with(id, notification, window, cx);
  }

  /// Asks which files of a turn to commit when they could not be committed by themselves.
  fn review_turn(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    self.plan_work(
      chat,
      false,
      |this, chat, plan, window, cx| {
        if plan.offers.is_empty() {
          this.tell_chat(
            &chat.read(cx).conversation.id.clone(),
            gpui_kit::component::notification::NotificationType::Info,
            trf("branchesAllWorkAlready", &[&plan.branch]),
            window,
            cx,
          );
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
    // A turn that combined conflicting files changed no file of the project; its result goes to the branch by itself.
    if chat.read(cx).resolving.is_some() {
      self.finish_fix(chat, window, cx);
      return;
    }
    // Work that waits to be moved stays where it is until the move is finished or cancelled.
    if self.combining.as_ref().is_some_and(|pending| pending.involves(&chat)) {
      return;
    }
    if !self.settings.read(cx).preferences.branch_after_turn {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    if conversation.working || !conversation.waiting.is_empty() || self.branch_jobs.contains_key(&conversation.id) {
      return;
    }
    // All of the work is on the branch, so the folder lets go of it. A turn that only talked comes here too, after its message
    // had brought the work back.
    if conversation.loose_files().is_empty() {
      self.set_aside(chat, None, window, cx);
      return;
    }
    // Outside a repository there is no branch, which is no failure of the turn. Neither is work the user made no branch for.
    if ws_git::repository_root(&conversation.folder).is_err() || conversation.branch_for_work().is_none() {
      return;
    }
    self.plan_work(
      chat,
      false,
      |this, chat, plan, window, cx| {
        // A message sent meanwhile started another turn, whose end commits these changes too.
        if chat.read(cx).conversation.working {
          return;
        }
        // A branch that is its own base has nothing a pull request could merge.
        let merge = this.merges_by_itself(cx) && plan.branch != plan.base;
        // Merging by itself takes files shared with other conversations along; a possible secret always waits for the user.
        let doubtful = plan.offers.iter().any(|offer| if merge { offer.notes.contains(&SECRET) } else { !offer.notes.is_empty() });
        if plan.offers.is_empty() {
          // The branch has all of it already, or the changes were taken back.
          chat.update(cx, |chat, cx| chat.place(&plan.files, &plan.parts, cx));
          this.set_aside(chat, None, window, cx);
        } else if doubtful {
          // Without the doubtful files the commit would be incomplete, so the user decides about all of them.
          this.offer_turn_review(chat, &plan.branch, window, cx);
        } else {
          this.commit_plan(chat, plan, if merge { After::Merge } else { After::Stay }, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Whether the work of a turn goes all the way into the base without the user. Committing each turn is the first step of that.
  pub(super) fn merges_by_itself(&self, cx: &App) -> bool {
    let preferences = &self.settings.read(cx).preferences;
    preferences.branch_after_turn && preferences.merge_after_turn
  }

  /// Commits everything a plan offers.
  fn commit_plan(&mut self, chat: Entity<Chat>, plan: BranchPlan, after: After, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = chosen_of(&plan.offers, &plan.files, &plan.parts, &plan.root);
    let target = WorkBranch { name: plan.branch, base: plan.base, merged: false, pushed: false, pull_request: None, aside: false };
    self.commit_to_branch(chat, target, chosen, after, window, cx);
  }

  /// Says that a turn was not committed by itself, with a button for the dialog that shows its files. A dialog opened unasked would
  /// take the keys from whatever the user is typing.
  fn offer_turn_review(&mut self, chat: Entity<Chat>, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
    let title = chat.read(cx).conversation.title.clone();
    let said = trf("branchesTitleNot", &[&title, &branch]);
    let (workspace, chat) = (cx.entity().downgrade(), chat.downgrade());
    let id = chat.upgrade().map(|chat| chat.read(cx).conversation.id.clone()).unwrap_or_default();
    // As content the button sits under the message instead of squeezing it.
    let notification = move || {
      let (workspace, chat) = (workspace.clone(), chat.clone());
      Notification::warning(said.clone()).autohide(false).content(move |_, _, cx| {
        let (workspace, chat) = (workspace.clone(), chat.clone());
        h_flex()
          .pt_2()
          .child(Button::new("review-turn-files").label(tr("branchesReviewFiles")).small().primary().on_click(cx.listener(
            move |this, _, window, cx| {
              this.dismiss(window, cx);
              // The conversation may have been deleted while the notification stood there.
              let Some(chat) = chat.upgrade() else { return };
              let _ = workspace.update(cx, |workspace, cx| workspace.review_turn(chat, window, cx));
            },
          )))
          .into_any_element()
      })
    };
    self.tell_chat_with(&id, notification, window, cx);
  }

  /// Reads in the background what the conversation has to commit and where to, and hands it to `done`.
  fn plan_work(
    &mut self,
    chat: Entity<Chat>,
    or_current: bool,
    done: impl FnOnce(&mut Self, Entity<Chat>, BranchPlan, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let (id, plan) = self.planning(&chat, or_current, None, cx);
    self.run_branch_job(id, plan, move |this, plan, window, cx| done(this, chat, plan, window, cx), window, cx);
  }

  /// What [`Self::plan_work`] reads in the background, with what only the window knows taken now. `name` stands for the branch
  /// of a conversation that has none yet, which nothing is created for.
  fn planning(
    &self,
    chat: &Entity<Chat>,
    or_current: bool,
    name: Option<&str>,
    cx: &App,
  ) -> (String, impl FnOnce() -> Result<BranchPlan, String> + Send + 'static) {
    let (parts, unclear) = (chat.read(cx).turn_parts.pending(), chat.read(cx).unclear.clone());
    let conversation = &chat.read(cx).conversation;
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let files = conversation.loose_files();
    let names = BranchNames {
      open: conversation.open_branch().cloned(),
      // A name whose branch was merged is not used again: the remote may still have that branch.
      kept: conversation.branch_for_work().or(name).map(str::to_owned),
      named: conversation.branch_named,
      or_current,
    };
    // The user is told when a file that is committed whole also holds the work of another conversation.
    let others: Vec<PathBuf> = self
      .chats
      .iter()
      .map(|other| &other.read(cx).conversation)
      .filter(|other| other.id != id && other.folder == folder && !other.archived && (other.unmerged() || other.working))
      .flat_map(|other| other.own_files())
      .collect();
    (id, move || plan_branch(&folder, names, files, parts, &unclear, &others))
  }

  /// The dialog before work is committed to a branch, and with `After::Push` also pushed.
  fn confirm_branch(&mut self, chat: Entity<Chat>, plan: BranchPlan, after: After, window: &mut Window, cx: &mut Context<Self>) {
    let BranchPlan { branch, base, offers, commits, files: asked, parts, root } = plan;
    let sent = tr("branchesGeneratedMessage");
    let (title, description, action) = match after {
      After::Wait | After::Stay | After::Merge => {
        (trf("branchesCommitWork", &[&branch]), trf("branchesTickedFiles", &[&branch, &sent, &base]), tr("branchesCommitBranch"))
      }
      After::Push => {
        // Commits that are there already go along, whoever made them.
        let along =
          if commits > 0 { trf("branchesAlreadyBranch", &[&(trn(commits, "commonCommit", "commonCommits")), &branch]) } else { String::new() };
        // A turn's work is usually on the branch by now, so there may be no file left to tick.
        let description = if offers.is_empty() {
          trf("branchesPushOpenRequest", &[&branch, &base])
        } else {
          trf("branchesTickedFilesCommitted", &[&branch, &sent, &branch, &along, &base])
        };
        (trf("branchesCommitPushWork", &[&branch]), description, tr("commonCommitPush"))
      }
      After::Direct => {
        // With no file left the commit is there already, such as after a push that failed.
        let description =
          if offers.is_empty() { trf("branchesPushCheckedOut", &[&branch]) } else { trf("branchesTickedFilesPushed", &[&branch, &sent, &branch]) };
        (trf("branchesCommitPushWork", &[&branch]), description, tr("commonCommitPush"))
      }
    };
    let (title, description) = (SharedString::from(title), SharedString::from(description));
    // Without files the dialog only confirms the push, so it draws no empty list.
    let listed = !offers.is_empty();
    let files = cx.new(|_| FileChoice::new(offers));
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chat, files, branch, base) = (workspace.clone(), chat.clone(), files.clone(), branch.clone(), base.clone());
      let (asked, parts, root) = (asked.clone(), parts.clone(), root.clone());
      alert
        .centered_modal()
        // Paths need more room than a question does.
        .when(listed, |alert| alert.width(PICKER_WIDTH))
        .title(title.clone())
        .description(description.clone())
        .children(listed.then(|| files.clone()))
        .confirm()
        .ok_text(action)
        .on_ok(move |_, window, cx| {
          let offers = &files.read(cx).offers;
          let nothing = !offers.iter().any(|offer| offer.chosen);
          let chosen = chosen_of(offers, &asked, &parts, &root);
          let target = WorkBranch { name: branch.clone(), base: base.clone(), merged: false, pushed: false, pull_request: None, aside: false };
          // What is on the branch already can be pushed without another commit.
          if nothing && after == After::Push && (commits > 0 || !listed) {
            workspace.update(cx, |this, cx| this.push_conversation(chat.clone(), target, Request::Ask, window, cx));
            return true;
          }
          if nothing && after == After::Direct && !listed {
            workspace.update(cx, |this, cx| this.push_checked_out(chat.clone(), branch.clone(), window, cx));
            return true;
          }
          // The dialog stays open until there is something to commit.
          if nothing {
            window.push_notification(crate::failure(tr("commonChooseLeastOne")), cx);
            return false;
          }
          workspace.update(cx, |this, cx| this.commit_to_branch(chat.clone(), target, chosen, after, window, cx));
          true
        })
    });
  }

  /// Writes the message and commits the files to the branch, then goes on to push it when the user asked for that.
  fn commit_to_branch(&mut self, chat: Entity<Chat>, target: WorkBranch, chosen: Chosen, after: After, window: &mut Window, cx: &mut Context<Self>) {
    self.commit_verified(chat, target, chosen, after, None, window, cx);
  }

  /// The same commit, which `verify` can still refuse once the files are read.
  #[allow(clippy::too_many_arguments)]
  fn commit_verified(
    &mut self,
    chat: Entity<Chat>,
    target: WorkBranch,
    chosen: Chosen,
    after: After,
    verify: Option<Verify>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    // `verify` comes with an approval from a phone, whose user cannot answer a dialog on this computer.
    let request = if verify.is_some() { Request::Open } else { Request::Ask };
    if matches!(after, After::Push | After::Direct) {
      chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    }
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let store = commit_key_store(cx);
    // Writing the message is a model request of the app's own, so a conversation at its limit gets none.
    let writer = MessageWriter::new(self.commit_generator(&project, cx)).unless(chat.read(cx).over_limit(cx));
    let branch = target.name.clone();
    let Chosen { whole, parts, settled } = chosen;
    let committed = parts.clone();
    self.run_branch_job(
      id,
      move || {
        // The branch the folder shows takes an ordinary commit, which also keeps the folder in step with it.
        if ws_git::checked_out_branch(&folder).as_deref() == Some(branch.as_str()) {
          let (summary, description) = writer.write(&store, &ws_git::diff_files(&folder, &whole)?)?;
          // An ordinary commit reads the files as it is made, so this is asked after the message, which takes long.
          verify.map_or(Ok(()), |verify| verify())?;
          let outcome = ws_git::commit(&folder, &whole, &summary, &description)?;
          return Ok((outcome.warning, ws_git::branch_tip(&folder, &branch)));
        }
        // The files are read first, so that edits made while the message is written are not committed under it.
        let commit = ws_git::prepare_work_commit(&folder, &branch, &parts, &whole)?.commit.ok_or(tr("branchesChangesBranch"))?;
        verify.map_or(Ok(()), |verify| verify())?;
        let (summary, description) = writer.write(&store, &commit.diff)?;
        commit.publish(&folder, &summary, &description)?;
        Ok((None, ws_git::branch_tip(&folder, &branch)))
      },
      move |this, (warning, tip): (Option<String>, Option<String>), window, cx| {
        if let Some(warning) = warning {
          this.tell_chat(&chat.read(cx).conversation.id.clone(), gpui_kit::component::notification::NotificationType::Error, warning, window, cx);
        }
        chat.update(cx, |chat, cx| {
          chat.place(&settled, &committed, cx);
          // The checked-out branch never becomes the conversation's own: discarding its work must not delete or rewind that branch.
          if after != After::Direct {
            chat.set_branch(target.clone(), cx);
          }
          // A commit the user asked for closes its issues; with a push they wait until the work is on the remote.
          if let Some(tip) = tip.as_deref().filter(|_| after == After::Wait) {
            chat.close_on_commit(tip, true, cx);
          }
        });
        this.refresh_job_status(&project, cx);
        match after {
          After::Push => this.push_conversation(chat, target, request, window, cx),
          After::Merge => this.push_conversation(chat, target, Request::Merge, window, cx),
          // A turn that ended while the message was written found the branch busy.
          After::Stay => this.branch_turn(chat, window, cx),
          After::Wait => this.set_aside(chat, None, window, cx),
          After::Direct => this.push_checked_out(chat, target.name, window, cx),
        }
      },
      window,
      cx,
    );
  }

  /// Commits what the conversation changed to its branch and sends nothing. A dialog asks only about doubtful files.
  pub(super) fn commit_conversation(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    // Nothing waits to be committed, so Commit only closes what was solved.
    if !chat.read(cx).conversation.changed {
      self.close_without_commit(chat, window, cx);
      return;
    }
    self.plan_work(
      chat,
      false,
      |this, chat, plan, window, cx| {
        if plan.offers.is_empty() {
          if this.close_without_commit(chat.clone(), window, cx) {
            return;
          }
          this.tell_chat(
            &chat.read(cx).conversation.id.clone(),
            gpui_kit::component::notification::NotificationType::Info,
            trf("branchesAllWorkAlready", &[&plan.branch]),
            window,
            cx,
          );
        } else if plan.offers.iter().any(|offer| !offer.notes.is_empty()) {
          this.confirm_branch(chat, plan, After::Wait, window, cx);
        } else {
          this.commit_plan(chat, plan, After::Wait, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Closes the solved issues of a conversation that has nothing to commit, naming the commit its folder is at. Returns whether
  /// there was any to close.
  fn close_without_commit(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let solved = chat.update(cx, |chat, _| chat.solved_numbers());
    let conversation = &chat.read(cx).conversation;
    if conversation.closable_issues(&solved, false).is_empty() {
      return false;
    }
    let (folder, delivered) = (conversation.folder.clone(), conversation.delivered.clone());
    let work = cx
      .background_executor()
      .spawn(async move { delivered.or_else(|| ws_git::checked_out_branch(&folder).and_then(|branch| ws_git::branch_tip(&folder, &branch))) });
    cx.spawn_in(window, async move |_, cx| {
      if let Some(commit) = work.await {
        let _ = chat.update(cx, |chat, cx| chat.close_on_commit(&commit, false, cx));
      }
    })
    .detach();
    true
  }

  /// Commit and push as picked in the Git menu. A conversation with a branch goes the way of an approval. One without sends its
  /// work to the checked-out branch, after the same dialog, and opens no pull request.
  pub(super) fn commit_and_push(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    // The approval also says why nothing can be pushed, and settles work outside a repository.
    if conversation.branch_for_work().is_some() || !conversation.approvable() || ws_git::repository_root(&conversation.folder).is_err() {
      return self.approve(chat, window, cx);
    }
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    self.plan_work(chat, true, |this, chat, plan, window, cx| this.confirm_branch(chat, plan, After::Direct, window, cx), window, cx);
  }

  /// The user approves the next step of a conversation's work: its changed code, or its pull request. Commit and push is confirmed in a
  /// dialog first, since it sends the work to the remote; merging a pull request is not, and opening
  /// one has its own dialog.
  pub(super) fn approve(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    // The second approval: the code is on the remote already.
    let conversation = &chat.read(cx).conversation;
    if let Some(branch) = conversation.open_branch().filter(|_| conversation.board_status() == Status::PullRequest).cloned() {
      // A merge that is known to fail is not tried: the fix is offered in its place.
      if chat.read(cx).conflicted {
        self.fix_conflicts(chat, window, cx);
        return;
      }
      match branch.pull_request {
        Some(number) => self.merge_request(chat, branch, number, window, cx),
        None => self.open_request(chat, branch, Request::Ask, window, cx),
      }
      return;
    }
    let conversation = &chat.read(cx).conversation;
    if !conversation.approvable() {
      window.push_notification(Notification::info(tr("branchesConversationNo")), cx);
      return;
    }
    // Without a repository there is nothing to push, and the user's approval is all it takes.
    if ws_git::repository_root(&conversation.folder).is_err() {
      chat.update(cx, |chat, cx| chat.settle(cx));
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    self.plan_work(
      chat,
      false,
      |this, chat, plan, window, cx| {
        let known = chat.read(cx).conversation.open_branch().is_some_and(|open| open.name == plan.branch);
        // Anything that would reach the remote is shown and confirmed first.
        if !plan.offers.is_empty() || plan.commits > 0 || known {
          this.confirm_branch(chat, plan, After::Push, window, cx);
        } else {
          this.tell_chat(
            &chat.read(cx).conversation.id.clone(),
            gpui_kit::component::notification::NotificationType::Info,
            trf("branchesAllWorkAlready", &[&plan.base]),
            window,
            cx,
          );
          chat.update(cx, |chat, cx| chat.settle(cx));
        }
      },
      window,
      cx,
    );
  }

  /// Pushes the branch to `origin` and goes on to open its pull request, as `request` says.
  fn push_conversation(&mut self, chat: Entity<Chat>, target: WorkBranch, request: Request, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let (branch, base) = (target.name.clone(), target.base.clone());
    // An issue the conversation was started from gets the branch linked to it.
    let items = conversation.items.opening().to_vec();
    self.run_branch_job(
      id,
      move || {
        // Only the service can create a linked branch, so this comes before the push creates it. The work is pushed either way.
        let unlinked = link_branch(&accounts, &folder, &items, &branch, &base).err();
        // Reading the login starts a system program, so it happens here.
        let credentials = credentials_for_repository(&accounts, &folder);
        ws_git::publish_branch(&folder, &branch, credentials.as_ref(), |_| {}).settled(&folder, credentials.as_ref())?;
        Ok(unlinked)
      },
      move |this, unlinked: Option<String>, window, cx| {
        if let Some(error) = unlinked {
          this.tell_chat(&chat.read(cx).conversation.id.clone(), gpui_kit::component::notification::NotificationType::Error, error, window, cx);
        }
        chat.update(cx, |chat, cx| {
          chat.set_branch(target.clone(), cx);
          chat.mark_pushed(cx);
        });
        this.refresh_job_status(&project, cx);
        // A turn that began meanwhile has changes to push first.
        if chat.read(cx).conversation.board_status() == Status::PullRequest {
          this.open_request(chat, target, request, window, cx);
        }
      },
      window,
      cx,
    );
  }

  /// Opens the pull request of a pushed branch, or takes the open one it has already: further commits went into that one.
  /// With `Request::Ask` a new one is only opened once the user has confirmed it in a dialog.
  fn open_request(&mut self, chat: Entity<Chat>, target: WorkBranch, request: Request, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let (source, base) = (target.name.clone(), target.base.clone());
    // An issue the conversation was started from is closed by the request once it is merged.
    let items = conversation.items.opening().to_vec();
    self.run_branch_job(
      id,
      move || {
        let (connection, repository) = repository_of(&accounts, &folder)?;
        let open = ws_hosting::pull_requests(&connection, &repository).map_err(|error| error.to_string())?;
        if let Some(found) = open.into_iter().find(|request| request.source == source && request.target == base) {
          return Ok(Found::Open(found.number));
        }
        // The conversation is named after what the user typed, which is not for others to read; the commits say what was done.
        let (title, mut description) = ws_git::branch_message(&folder, &source, &base)?;
        // The dialog adds the line that closes the issue itself, when the request is sent.
        if request == Request::Ask {
          let url = ws_git::remote_url(&folder).ok_or(tr("branchesRepositoryNo"))?;
          // Azure branches are often named after their work item, which the field then starts with.
          let work_item = source.parse().ok().filter(|_| connection.account.provider == ws_hosting::Provider::AzureDevOps);
          return Ok(Found::Draft(Box::new(PullRequestTarget {
            remote_url: url,
            source,
            unpushed: 0,
            published: true,
            suggested_title: title,
            suggested_description: description,
            base: Some(base),
            work_item,
            conversations: vec![items.to_vec()],
          })));
        }
        let name = format!("{}/{}", repository.namespace, repository.name);
        description = ws_conversation::closing_description(&description, ws_conversation::linked_issue(&items, &name));
        let new = ws_hosting::NewPullRequest { title, description, source, target: base, draft: false, work_item: None };
        ws_hosting::create_pull_request(&connection, &repository, &new)
          .map(|request| Found::Open(request.number))
          .map_err(|error| trf("branchesBranchPushed", &[&error]))
      },
      move |this, found, window, cx| match found {
        Found::Open(number) => {
          chat.update(cx, |chat, cx| chat.set_pull_request(number, cx));
          // The work leaves the folder before the merge, so that the base can be brought forward over it afterwards.
          this.set_aside(chat, (request == Request::Merge).then_some((target, number)), window, cx);
        }
        Found::Draft(draft) => this.confirm_request(chat, target, *draft, window, cx),
      },
      window,
      cx,
    );
  }

  /// The dialog before a pull request is opened: its texts and target can be changed, and an issue or work item linked. Closing it
  /// leaves the branch pushed, and Create pull request asks again.
  fn confirm_request(&mut self, chat: Entity<Chat>, branch: WorkBranch, draft: PullRequestTarget, window: &mut Window, cx: &mut Context<Self>) {
    self.open_pull_request_dialog(
      draft,
      move |this, opened, window, cx| {
        // The merge and the conflict checks follow the branch the request goes into, which may have been changed in the dialog.
        if opened.target != branch.base {
          let moved = WorkBranch { base: opened.target.clone(), ..branch.clone() };
          chat.update(cx, |chat, cx| chat.set_branch(WorkBranch { pushed: true, ..moved }, cx));
        }
        chat.update(cx, |chat, cx| chat.set_pull_request(opened.number, cx));
        this.set_aside(chat.clone(), None, window, cx);
      },
      window,
      cx,
    );
  }

  /// Has the hosting service merge the pull request into the base, after which the conversation is done.
  pub(super) fn merge_request(&mut self, chat: Entity<Chat>, target: WorkBranch, number: u64, window: &mut Window, cx: &mut Context<Self>) {
    self.merge_reviewed(chat, target, number, None, window, cx);
  }

  /// The same merge. With `reviewed` it was asked for from a phone: only that commit is merged, and nothing the user did not
  /// ask for there follows, such as having the assistant fix conflicts.
  pub(super) fn merge_reviewed(
    &mut self,
    chat: Entity<Chat>,
    target: WorkBranch,
    number: u64,
    reviewed: Option<String>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let remote = reviewed.is_some();
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let (branch, base) = (target.name.clone(), target.base.clone());
    // The branch is removed once merged, as one merged on the service's own pages is.
    let (merged_branch, named) = (target.clone(), conversation.branch_named);
    self.run_branch_job(
      id,
      move || {
        let (connection, repository) = repository_of(&accounts, &folder)?;
        let head = ws_git::branch_tip(&folder, &branch).ok_or_else(|| trf("branchesNoLocalBranch", &[&branch]))?;
        // A commit made since the review is not what was agreed to. The service in turn refuses a head that is not its own.
        if reviewed.as_ref().is_some_and(|reviewed| reviewed != &head) {
          return Err(tr("remoteMergeMoved").to_string());
        }
        // A service that does not require its checks would merge over failed ones, so they are looked at first. Only GitHub
        // reports them; elsewhere, and when they cannot be read, the service decides. Of a list only partly read, every failure
        // that was returned still stops the merge.
        if let Ok(status) = ws_hosting::review_status(&connection, &repository, number) {
          let failed = ws_hosting::failed_checks(&status.checks);
          if !failed.is_empty() {
            return Ok(MergeOutcome::ChecksFailed(failed.into_iter().map(str::to_string).collect()));
          }
        }
        let refused = ws_hosting::merge_pull_request(&connection, &repository, number, &head).err();
        // The merge stands, or the base moved on and the fetch shows how; a remote that cannot be asked now is read by the user's next fetch.
        let credentials = credentials_for_repository(&accounts, &folder);
        if let Err(error) = ws_git::fetch(&folder, credentials.as_ref(), |_| {}) {
          ws_activity::error("git", || format!("the merged base was not fetched: {error}"));
        }
        // The service words a conflict in its own way, so the branches themselves are asked.
        match refused {
          Some(error) if ws_git::remote_conflicts(&folder, &branch, &base).map_or(true, |files| files.is_empty()) => Err(error.to_string()),
          Some(_) => Ok(MergeOutcome::Conflicts),
          None => {
            clean_up(&folder, &merged_branch, named);
            Ok(MergeOutcome::Merged(head))
          }
        }
      },
      move |this, outcome, window, cx| {
        // Failed checks are the assistant's to fix when the user asks for it.
        if let MergeOutcome::ChecksFailed(checks) = &outcome {
          let said = trf("branchesPullRequest", &[&number, &checks.join(", ")]);
          super::remote_tasks::note_branch_problem(&chat.read(cx).conversation.id.clone(), said, cx);
          this.offer_check_fix(chat, number, checks, window, cx);
          return;
        }
        if matches!(outcome, MergeOutcome::Conflicts) {
          let said = trf("branchesPullRequestNumber", &[&number, &target.base]);
          super::remote_tasks::note_branch_problem(&chat.read(cx).conversation.id.clone(), said, cx);
          // Merging by itself hands the conflicts to the assistant, a few times before the user is asked.
          if !remote && this.merges_by_itself(cx) && chat.read(cx).fixes < AUTOMATIC_FIXES {
            chat.update(cx, |chat, _| chat.fixes += 1);
            this.fix_conflicts(chat, window, cx);
          } else {
            let said = trf("branchesPullRequestNumber", &[&number, &target.base]);
            this.offer_fix(chat, said, window, cx);
          }
          return;
        }
        chat.update(cx, |chat, cx| {
          chat.fixes = 0;
          if let MergeOutcome::Merged(commit) = outcome {
            // The service merged it, also where it rewrote the commits.
            chat.arm_solved_issues(&commit, false, cx);
            chat.note_delivered(Some(commit));
          }
          chat.settle(cx);
        });
        // The approval of the merge covers bringing the folder up to it, whatever merges by itself.
        let folder = chat.read(cx).conversation.folder.clone();
        this.catch_up(folder, target.base.clone(), true, window, cx);
        this.refresh_job_status(&project, cx);
      },
      window,
      cx,
    );
  }

  /// Looks whether pushed branches were merged on the remote, which finishes their conversations. With `fetch` the remote
  /// is asked first, at most once a minute; without it only what was fetched already is read.
  pub(super) fn check_merged(&mut self, fetch: bool, cx: &mut Context<Self>) {
    self.check_bases(cx);
    if self.merge_check.is_some() || (fetch && self.merge_checked.is_some_and(|at| at.elapsed() < MERGE_CHECK_INTERVAL)) {
      return;
    }
    let waiting: Vec<_> = self
      .chats
      .iter()
      .filter_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let branch = conversation.open_branch().filter(|_| conversation.board_status() == Status::PullRequest && !conversation.pushing)?;
        Some((chat.downgrade(), conversation.folder.clone(), branch.clone(), conversation.branch_named))
      })
      .collect();
    if waiting.is_empty() {
      return;
    }
    if fetch {
      self.merge_checked = Some(Instant::now());
    }
    let accounts = self.settings.read(cx).accounts.clone();
    let work = cx.background_executor().spawn(async move {
      let mut fetched = HashSet::new();
      let mut merged = Vec::new();
      for (chat, folder, branch, named) in waiting {
        if fetch && fetched.insert(folder.clone()) {
          let credentials = credentials_for_repository(&accounts, &folder);
          // Nobody asked for this, so a remote that cannot be reached is only logged.
          if let Err(error) = ws_git::fetch(&folder, credentials.as_ref(), |_| {}) {
            ws_activity::error("git", || format!("merged branches could not be looked for: {error}"));
          }
        }
        // A branch removed on the remote and pruned here has nothing left to merge either.
        if ws_git::merged_on_remote(&folder, &branch.name, &branch.base) || (branch.pushed && ws_git::branch_is_gone(&folder, &branch.name)) {
          // Read before the clean-up removes the branch.
          let commit = ws_git::branch_tip(&folder, &branch.name);
          clean_up(&folder, &branch, named);
          merged.push((chat, branch, commit));
        }
      }
      merged
    });
    self.merge_check = Some(cx.spawn(async move |this, cx| {
      let merged = work.await;
      let _ = this.update(cx, |this, cx| {
        this.merge_check = None;
        for (chat, branch, commit) in merged {
          let _ = chat.update(cx, |chat, cx| {
            // Further work may have been committed while the remote was asked.
            if chat.conversation.open_branch() == Some(&branch) && chat.conversation.board_status() == Status::PullRequest {
              chat.note_delivered(commit);
              chat.settle(cx);
            }
          });
        }
        // The fetch may have shown that a base moved on, or that another request conflicts now.
        this.check_bases(cx);
        cx.notify();
      });
    }));
  }
}
