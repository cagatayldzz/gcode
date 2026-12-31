//! The work of one or several conversations put onto one branch, without a checkout. Everything is computed first and changes nothing;
//! files both sides changed are written out to be resolved, and only then one commit moves the branch and the old branches go.

use super::{
  conflicts::{clear, marked_text, sides, WORK_FOLDER},
  discard::delete_at,
  *,
};
use crate::claims::{apply, updated};
use git2::Tree;

/// The work of one conversation that is not on the target yet.
#[derive(Clone, Debug, Default)]
pub struct Source {
  /// The branch that holds its committed work, with the branch it goes to.
  pub branch: Option<(String, String)>,
  /// Its changes that are not committed yet, in the order they were made.
  pub parts: Vec<Part>,
  /// Its branch is deleted once the work is on the target.
  pub remove: bool,
}

/// A prepared move: what would happen, and what publishing it needs.
#[derive(Clone, Debug)]
pub struct Combination {
  /// The branch the work goes to.
  pub target: String,
  /// The files the commit changes.
  pub files: Vec<PathBuf>,
  /// The files both sides changed in ways Git cannot combine, which wait to be resolved.
  pub conflicts: Vec<PathBuf>,
  /// The files one side removed and another changed. The changed version is kept: a conflict never removes a file.
  pub kept: Vec<PathBuf>,
  /// The files with uncommitted changes that stay where they are, since they build on work of others.
  pub left: Vec<PathBuf>,
  /// The branches that are deleted afterwards.
  pub removed: Vec<String>,
  /// Where the files to resolve are written, relative to the repository.
  pub folder: PathBuf,
  /// The message of the commit, taken from the commits that move; empty when there are none.
  pub message: String,
  /// Where the local branch was, if there was one, and the commit the new one goes on top of.
  local: Option<Oid>,
  parent: Oid,
  /// The tree of the commit, with markers in the conflicting files.
  tree: Oid,
  markers: Vec<String>,
  /// The branches as they were read, so that work added meanwhile is not lost.
  tips: Vec<(String, Oid)>,
  /// The versions the folder may hold of a file that was resolved.
  sides: Vec<Oid>,
}

/// The commit `target` is at, taking `origin` into account: the local branch, and the commit work goes on top of. A branch that only
/// `origin` has, or that is behind it, continues from there; one that diverged is refused, so that remote commits are never lost.
fn tips_of(repository: &Repository, target: &str) -> Result<(Option<Oid>, Option<Oid>), String> {
  let local = repository.find_branch(target, BranchType::Local).ok().map(|branch| branch.get().peel_to_commit().map(|commit| commit.id()));
  let local = local.transpose().map_err(message)?;
  let remote = remote_tip(repository, target);
  let parent = match (local, remote) {
    (Some(local), Some(remote)) if local != remote => {
      if repository.graph_descendant_of(remote, local).map_err(message)? {
        Some(remote)
      } else if repository.graph_descendant_of(local, remote).map_err(message)? {
        Some(local)
      } else {
        return Err(format!("{target} and origin/{target} both have commits of their own. Bring them together first."));
      }
    }
    (local, remote) => local.or(remote),
  };
  Ok((local, parent))
}

/// Reads what putting the work of `sources` onto `target` would give. Nothing changes.
pub fn prepare_combination(path: &Path, target: &str, sources: &[Source]) -> Result<Combination, String> {
  let repository = Repository::discover(path).map_err(message)?;
  crate::operation::require_idle(&repository)?;
  if is_checked_out(&repository, target) || sources.iter().any(|source| source.branch.as_ref().is_some_and(|(_, base)| base == target)) {
    return Err(format!("{target} is the branch the work is based on, so work cannot be moved onto it. It is merged there instead."));
  }
  let (local, parent) = tips_of(&repository, target)?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  if parent.is_some() {
    crate::linked::require_branch_available(&repository, target)?;
  } else {
    crate::check_new_branch(path, target)?;
  }
  // A branch that does not exist yet starts where the work does.
  let parent = parent.unwrap_or(head.id());
  let commit_tree_of = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let start_tree = commit_tree_of(parent)?;
  let mut current = start_tree.id();
  let (mut conflicts, mut kept, mut left) = (Vec::new(), Vec::new(), Vec::new());
  let (mut markers, mut tips, mut versions, mut texts, mut removed) = (Vec::new(), Vec::new(), vec![parent], Vec::new(), Vec::new());
  for source in sources {
    let branch = source.branch.as_ref().filter(|(name, _)| name != target && repository.find_branch(name, BranchType::Local).is_ok());
    let (ancestor, mut theirs, label) = match branch {
      Some((name, base)) => {
        let (base_tip, tip) = merge_sides(&repository, name, base)?;
        let start = aside::start_of(&repository, tip, base_tip, base)?;
        tips.push((name.clone(), tip));
        versions.push(tip);
        let mut walk = repository.revwalk().map_err(message)?;
        walk.push(tip).map_err(message)?;
        walk.hide(start).map_err(message)?;
        if walk.next().is_some() {
          texts.push(squash_message(&repository, &[start], tip, name)?);
        }
        if source.remove && !is_checked_out(&repository, name) && crate::main_branch(path).as_deref() != Some(name.as_str()) {
          removed.push(name.clone());
        }
        (commit_tree_of(start)?, commit_tree_of(tip)?, name.clone())
      }
      None => (head.tree().map_err(message)?, head.tree().map_err(message)?, "uncommitted".to_string()),
    };
    let (with_parts, tangled) = apply(&repository, &theirs, &source.parts)?;
    left.extend(tangled);
    theirs = repository.find_tree(with_parts).map_err(message)?;
    let ours = repository.find_tree(current).map_err(message)?;
    current = merge_trees(&repository, &ancestor, &ours, &theirs, (target, &label), &mut conflicts, &mut kept)?;
    markers.extend([format!("<<<<<<< {target}"), format!(">>>>>>> {label}")]);
    // The folder may still show a file as the source had it.
    versions.push(repository.commit(None, &head.author(), &head.committer(), "Source of moved work", &theirs, &[]).map_err(message)?);
  }
  let tree = repository.find_tree(current).map_err(message)?;
  let files = changed_files(&repository, &start_tree, &tree)?;
  for list in [&mut conflicts, &mut kept, &mut left] {
    list.sort();
    list.dedup();
  }
  let folder = Path::new(WORK_FOLDER).join(format!("move-{}", target.replace('/', "-")));
  let text = match texts.as_slice() {
    [only] => only.clone(),
    [] => String::new(),
    many => {
      let summaries: Vec<String> = many.iter().filter_map(|text| text.lines().next()).map(|line| format!("- {line}")).collect();
      format!("{}\n\n{}", many[0].lines().next().unwrap_or_default(), summaries.join("\n"))
    }
  };
  Ok(Combination {
    target: target.to_owned(),
    files,
    conflicts,
    kept,
    left,
    removed,
    folder,
    message: text,
    local,
    parent,
    tree: current,
    markers,
    tips,
    sides: versions,
  })
}

/// Combines the change from `ancestor` to `theirs` into `ours`. A file both changed in ways Git cannot combine gets both versions with
/// markers around them; a removed one that the other side changed keeps the changed version.
fn merge_trees(
  repository: &Repository,
  ancestor: &Tree,
  ours: &Tree,
  theirs: &Tree,
  names_of: (&str, &str),
  conflicts: &mut Vec<PathBuf>,
  kept: &mut Vec<PathBuf>,
) -> Result<Oid, String> {
  let mut index = repository.merge_trees(ancestor, ours, theirs, None).map_err(message)?;
  let found = sides(&index)?;
  let mut versions = Vec::new();
  let mut unreadable = Vec::new();
  for (file, sides) in &found {
    index.conflict_remove(file).map_err(message)?;
    let version = match (&sides.branch, &sides.base) {
      (None, None) => None,
      (Some(ours), Some(theirs)) => match marked_text(repository, sides, names_of)? {
        Some(text) => {
          conflicts.push(file.clone());
          let mode = if sides.ancestor.as_ref().is_some_and(|ancestor| ancestor.mode == ours.mode) { theirs.mode } else { ours.mode };
          Some((repository.blob(&text).map_err(message)?, mode))
        }
        None => {
          unreadable.push(file.clone());
          None
        }
      },
      (Some(only), None) | (None, Some(only)) => {
        kept.push(file.clone());
        Some((only.id, only.mode))
      }
    };
    versions.push((file.clone(), version));
  }
  if !unreadable.is_empty() {
    return Err(format!("These files conflict and are not text: {}. Choose a version of them yourself first.", names(&unreadable)));
  }
  let merged = index.write_tree_to(repository).map_err(message)?;
  let merged = repository.find_tree(merged).map_err(message)?;
  updated(repository, &merged, versions.iter().map(|(file, version)| (file.as_path(), *version)))
}

impl Combination {
  /// The files somebody has to look at before publishing.
  pub fn to_resolve(&self) -> Vec<PathBuf> {
    self.conflicts.iter().chain(&self.kept).cloned().collect()
  }

  /// Writes the files to resolve into a folder of their own, which Git ignores. No branch, index or file of the project changes.
  pub fn write_conflicts(&self, path: &Path) -> Result<(), String> {
    let repository = Repository::discover(path).map_err(message)?;
    let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
    let tree = repository.find_tree(self.tree).map_err(message)?;
    clear(workdir, &self.folder)?;
    let failed = |error: std::io::Error| format!("Could not write the conflicting files: {error}");
    fs::create_dir_all(confined(workdir, &self.folder)?).map_err(failed)?;
    fs::write(confined(workdir, &Path::new(WORK_FOLDER).join(".gitignore"))?, "*\n").map_err(failed)?;
    for file in self.to_resolve() {
      let Some((id, _)) = in_tree(&tree, &file) else { continue };
      let place = confined(workdir, &self.folder.join(&file))?;
      fs::create_dir_all(place.parent().unwrap_or(workdir)).map_err(failed)?;
      fs::write(place, repository.find_blob(id).map_err(message)?.content()).map_err(failed)?;
    }
    Ok(())
  }

  /// Removes the files written for resolving, when the move is given up.
  pub fn cancel(&self, path: &Path) -> Result<(), String> {
    let repository = Repository::discover(path).map_err(message)?;
    clear(repository.workdir().ok_or("The repository has no working folder.")?, &self.folder)
  }

  /// Commits the work to the target and deletes the branches it came from. Refused, changing nothing, while a file still has markers
  /// or when a branch moved since it was read. `written` is the message for work that brings none of its own. Returns what needs the user
  /// afterwards, if anything.
  pub fn publish(&self, path: &Path, written: &str) -> Result<Option<String>, String> {
    let repository = Repository::discover(path).map_err(message)?;
    let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
    crate::operation::require_idle(&repository)?;
    for (branch, tip) in &self.tips {
      let now = repository.find_branch(branch, BranchType::Local).and_then(|found| found.get().peel_to_commit()).map_err(message)?;
      if now.id() != *tip {
        return Err(format!("{branch} got new commits meanwhile. Start the move again."));
      }
    }
    if tips_of(&repository, &self.target)? != (self.local, self.local.map(|_| self.parent).or_else(|| remote_tip(&repository, &self.target))) {
      return Err(format!("{} changed meanwhile. Start the move again.", self.target));
    }
    let tree = repository.find_tree(self.tree).map_err(message)?;
    let mut resolved = Vec::new();
    let mut unfinished = Vec::new();
    for file in self.to_resolve() {
      let Some((_, mode)) = in_tree(&tree, &file) else { continue };
      let place = confined(workdir, &self.folder.join(&file))?;
      // A link would bring in a file from somewhere else.
      let text = place.symlink_metadata().is_ok_and(|found| found.is_file()).then(|| fs::read(&place).ok()).flatten();
      match text {
        Some(text) if !text.split(|byte| *byte == b'\n').any(|line| self.markers.iter().any(|marker| line.starts_with(marker.as_bytes()))) => {
          resolved.push((file, Some((repository.blob(&text).map_err(message)?, mode))));
        }
        _ => unfinished.push(file),
      }
    }
    if !unfinished.is_empty() {
      return Err(format!("The conflicts in {} are not resolved yet.", names(&unfinished)));
    }
    let id = updated(&repository, &tree, resolved.iter().map(|(file, version)| (file.as_path(), *version)))?;
    let parent = repository.find_commit(self.parent).map_err(message)?;
    let before = self.local.map_or_else(|| NO_COMMIT.to_owned(), |local| local.to_string());
    let text = if self.message.is_empty() { written } else { &self.message };
    // Work that is on the target already needs no commit; a branch that is behind `origin` or new still has to move.
    let tip = if id == parent.tree_id() { self.parent } else { commit_tree(&repository, path, id, &[self.parent], text)? };
    // Threads without any work make no branch.
    let nothing = self.local.is_none() && tip == self.parent && remote_tip(&repository, &self.target).is_none();
    if self.local != Some(tip) && !nothing {
      move_branch(&repository, &self.target, tip, &before, "Move the work of a conversation")?;
    }
    // The work is on the target from here on: what goes wrong now is told, not taken back.
    let mut problems = Vec::new();
    for (branch, tip) in self.tips.iter().filter(|(branch, _)| self.removed.contains(branch)) {
      if let Err(error) = crate::linked::require_branch_available(&repository, branch).and_then(|()| delete_at(workdir, branch, *tip)) {
        problems.push(format!("The old branch {branch} was kept: {error}"));
      }
    }
    if let Err(error) = self.settle_folder(&repository, workdir, tip, &resolved).and_then(|()| clear(workdir, &self.folder)) {
      problems.push(format!("The folder was not brought up to date: {error}"));
    }
    Ok((!problems.is_empty()).then(|| problems.join(" ")))
  }

  /// Gives the folder the resolved version of the files it still has exactly as one side had them. Any other content is somebody's
  /// edit and stays.
  fn settle_folder(&self, repository: &Repository, workdir: &Path, commit: Oid, resolved: &[(PathBuf, Version)]) -> Result<(), String> {
    if resolved.is_empty() || is_checked_out(repository, &self.target) {
      return Ok(());
    }
    let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
    let after = tree(commit)?;
    let sides: Vec<Tree> = self.sides.iter().map(|id| tree(*id)).collect::<Result<_, _>>()?;
    let files: Vec<PathBuf> = resolved.iter().map(|(file, _)| file.clone()).collect();
    let scratch = tempfile::Builder::new().prefix("combine-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
    let (folder, result) = (scratch.path().join("folder"), scratch.path().join("result"));
    let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
    run(workdir, &folder, "read-tree", [head.id().to_string()])?;
    add_from_folder(workdir, &folder, &files)?;
    run(workdir, &result, "read-tree", [commit.to_string()])?;
    let folder = Index::open(&folder).map_err(message)?;
    for file in &files {
      let here = in_index(&folder, file);
      if here != in_tree(&after, file) && sides.iter().any(|side| in_tree(side, file) == here) {
        write_merged(workdir, &result, file, in_tree(&after, file).is_some())?;
      }
    }
    Ok(())
  }
}
