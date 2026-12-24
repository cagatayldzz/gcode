//! Conflicts between a work branch and its base, handed out to be combined by hand (usually by the assistant that did the work) and
//! taken back as a merge of the base into the branch. The base itself never changes here, so the user still decides about the merge.

use super::*;
use git2::{merge_file, FileMode, MergeFileInput, MergeFileOptions};
use std::collections::BTreeMap;

/// The folder in the repository that holds the files to combine. It ignores itself, so it never shows up as a change; inside the
/// repository an assistant may write to it without asking.
pub(super) const WORK_FOLDER: &str = ".merge-conflicts";

/// The conflicts of a branch, written out as files to combine. The two commits are fixed: whatever happens to the branches meanwhile,
/// the result belongs to what was handed out.
#[derive(Clone, Debug)]
pub struct Resolution {
  pub branch: String,
  pub base: String,
  /// Where the files to combine are, relative to the repository; each has the path there that it has in the repository.
  pub folder: PathBuf,
  /// The files that hold conflict markers.
  pub marked: Vec<PathBuf>,
  /// The files one side removed (or renamed) and the other changed. The changed version is kept: a conflict never removes a file.
  pub kept: Vec<PathBuf>,
  branch_tip: Oid,
  base_tip: Oid,
}

/// The versions of one conflicting file; a side without it removed it or never had it.
#[derive(Default)]
pub(super) struct Sides {
  pub(super) ancestor: Option<IndexEntry>,
  pub(super) branch: Option<IndexEntry>,
  pub(super) base: Option<IndexEntry>,
}

/// The conflicts of a prospective merge by path. A rename has its versions under different paths, and each is a file of its own then.
pub(super) fn sides(index: &Index) -> Result<BTreeMap<PathBuf, Sides>, String> {
  let mut found: BTreeMap<PathBuf, Sides> = BTreeMap::new();
  for conflict in index.conflicts().map_err(message)? {
    let conflict = conflict.map_err(message)?;
    let path = |entry: &IndexEntry| crate::commit::git_path(&entry.path).map(PathBuf::from).ok_or("A conflicting file has an unreadable name.");
    if let Some(entry) = conflict.ancestor {
      let place = path(&entry)?;
      found.entry(place).or_default().ancestor = Some(entry);
    }
    if let Some(entry) = conflict.our {
      let place = path(&entry)?;
      found.entry(place).or_default().branch = Some(entry);
    }
    if let Some(entry) = conflict.their {
      let place = path(&entry)?;
      found.entry(place).or_default().base = Some(entry);
    }
  }
  Ok(found)
}

impl Sides {
  /// The version whose mode the combined file has: the side that changed it, else the branch.
  fn model(&self) -> Option<&IndexEntry> {
    match (&self.ancestor, &self.branch, &self.base) {
      (Some(ancestor), Some(branch), Some(base)) if branch.mode == ancestor.mode => Some(base),
      (_, branch, base) => branch.as_ref().or(base.as_ref()),
    }
  }
}

/// The start of the lines that only an unfinished file has. The names in them tell them from markers a file holds as its own text.
pub(super) fn markers(branch: &str, base: &str) -> [String; 2] {
  [format!("<<<<<<< {branch}"), format!(">>>>>>> {base}")]
}

/// Both versions of a file in one text, with markers around what Git could not combine; `None` when it is no text.
pub(super) fn marked_text(repository: &Repository, sides: &Sides, names: (&str, &str)) -> Result<Option<Vec<u8>>, String> {
  let content = |entry: &Option<IndexEntry>| match entry {
    // A link or a submodule is one value, of which nothing can be combined.
    Some(entry) if entry.mode & 0o170000 != 0o100000 => Ok(None),
    Some(entry) => repository.find_blob(entry.id).map(|blob| (!blob.is_binary()).then(|| blob.content().to_vec())).map_err(message),
    None => Ok(Some(Vec::new())),
  };
  let (Some(ancestor), Some(branch), Some(base)) = (content(&sides.ancestor)?, content(&sides.branch)?, content(&sides.base)?) else {
    return Ok(None);
  };
  three_way(&ancestor, &branch, &base, names).map(Some)
}

/// Three versions of a text in one, with markers that carry `names` where the last two cannot be combined.
pub(super) fn three_way(ancestor: &[u8], ours: &[u8], theirs: &[u8], names: (&str, &str)) -> Result<Vec<u8>, String> {
  let input = |content| {
    let mut input = MergeFileInput::new();
    input.content(content).mode(Some(FileMode::Blob));
    input
  };
  let mut options = MergeFileOptions::new();
  // The version both started from shows what each side changed, which is what has to survive.
  options.style_diff3(true);
  options.ancestor_label("before both").map_err(message)?;
  options.our_label(names.0).map_err(message)?;
  options.their_label(names.1).map_err(message)?;
  let merged = merge_file(&input(ancestor), &input(ours), &input(theirs), Some(&mut options)).map_err(message)?;
  Ok(merged.content().to_vec())
}

/// Writes the files to combine into `folder` of the work folder, which replaces what an earlier try left there.
pub(super) fn hand_out(workdir: &Path, folder: &Path, files: Vec<(&PathBuf, Vec<u8>)>) -> Result<(), String> {
  clear(workdir, folder)?;
  let failed = |error: std::io::Error| format!("Could not write the conflicting files: {error}");
  fs::create_dir_all(confined(workdir, folder)?).map_err(failed)?;
  fs::write(confined(workdir, &Path::new(WORK_FOLDER).join(".gitignore"))?, "*\n").map_err(failed)?;
  for (file, text) in files {
    let place = confined(workdir, &folder.join(file))?;
    fs::create_dir_all(place.parent().unwrap_or(workdir)).map_err(failed)?;
    fs::write(place, text).map_err(failed)?;
  }
  Ok(())
}

/// The text of a combined file, once it is there and no line of it starts with one of the `markers`.
pub(super) fn finished(workdir: &Path, file: &Path, markers: &[String; 2]) -> Result<Option<Vec<u8>>, String> {
  let place = confined(workdir, file)?;
  // A link would bring in a file from somewhere else.
  let text = place.symlink_metadata().is_ok_and(|found| found.is_file()).then(|| fs::read(&place).ok()).flatten();
  Ok(text.filter(|text| !text.split(|byte| *byte == b'\n').any(|line| markers.iter().any(|marker| line.starts_with(marker.as_bytes())))))
}

/// Removes the files handed out for one branch, and the folder around them when no other branch has any.
pub(super) fn clear(workdir: &Path, folder: &Path) -> Result<(), String> {
  let place = confined(workdir, folder)?;
  match place.symlink_metadata() {
    Ok(found) if found.is_dir() => fs::remove_dir_all(&place).map_err(|error| format!("Could not empty {}: {error}", folder.display()))?,
    Ok(_) => return Err(format!("{} is in the way. Remove it and try again.", folder.display())),
    Err(_) => {}
  }
  let around = workdir.join(WORK_FOLDER);
  let alone = fs::read_dir(&around).is_ok_and(|entries| entries.flatten().all(|entry| entry.file_name() == ".gitignore"));
  if alone {
    // What stays behind is ignored by Git, and the next conflict uses it again.
    let _ = fs::remove_file(around.join(".gitignore"));
    let _ = fs::remove_dir(&around);
  }
  Ok(())
}

/// The commits a pull request combines: the base as `origin` has it (the local one without that), and the branch.
fn against_remote(repository: &Repository, branch: &str, base: &str) -> Result<(Oid, Oid), String> {
  let (local, branch) = merge_sides(repository, branch, base)?;
  Ok((remote_tip(repository, base).unwrap_or(local), branch))
}

/// The files that keep the pull request of `branch` from merging into `base`, going by what was last fetched.
pub fn remote_conflicts(path: &Path, branch: &str, base: &str) -> Result<Vec<PathBuf>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (base_tip, branch_tip) = against_remote(&repository, branch, base)?;
  conflicting(&merged_index(&repository, branch_tip, base_tip)?)
}

/// Writes the files that `branch` and `base` changed in ways Git cannot combine into a folder of their own. No branch, no index and
/// none of the project's files change. `None` when there is no conflict.
pub fn prepare_resolution(path: &Path, branch: &str, base: &str) -> Result<Option<Resolution>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let (base_tip, branch_tip) = against_remote(&repository, branch, base)?;
  let conflicts = sides(&merged_index(&repository, branch_tip, base_tip)?)?;
  if conflicts.is_empty() {
    return Ok(None);
  }
  let (mut files, mut unreadable) = (Vec::new(), Vec::new());
  let (mut marked, mut kept) = (Vec::new(), Vec::new());
  for (file, sides) in &conflicts {
    match (&sides.branch, &sides.base) {
      // Both sides agree that it is gone from here.
      (None, None) => {}
      (Some(_), Some(_)) => match marked_text(&repository, sides, (branch, base))? {
        Some(text) => {
          files.push((file, text));
          marked.push(file.clone());
        }
        None => unreadable.push(file.clone()),
      },
      (Some(only), None) | (None, Some(only)) => match repository.find_blob(only.id) {
        Ok(blob) if only.mode & 0o170000 == 0o100000 => {
          files.push((file, blob.content().to_vec()));
          kept.push(file.clone());
        }
        _ => unreadable.push(file.clone()),
      },
    }
  }
  if !unreadable.is_empty() {
    return Err(format!("{branch} conflicts with {base} in files that are not text: {}. Choose a version yourself.", names(&unreadable)));
  }
  let folder = Path::new(WORK_FOLDER).join(branch.replace('/', "-"));
  hand_out(workdir, &folder, files)?;
  Ok(Some(Resolution { branch: branch.to_owned(), base: base.to_owned(), folder, marked, kept, branch_tip, base_tip }))
}

/// What merging the base into the branch gives, conflicts included. The branch is "ours" here.
fn merged_index(repository: &Repository, branch: Oid, base: Oid) -> Result<Index, String> {
  let (branch, base) = (repository.find_commit(branch).map_err(message)?, repository.find_commit(base).map_err(message)?);
  repository.merge_commits(&branch, &base, None).map_err(message)
}

impl Resolution {
  /// Commits the combined files to the branch as a merge of its base, after which it merges without a conflict. Refused while a file
  /// is missing or still has markers, and when the branch moved meanwhile; everything outside the conflicts is as Git merges it.
  /// Returns what went wrong after the commit, if anything.
  pub fn publish(&self, path: &Path) -> Result<Option<String>, String> {
    let repository = Repository::discover(path).map_err(message)?;
    let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
    crate::operation::require_idle(&repository)?;
    crate::linked::require_branch_available(&repository, &self.branch)?;
    if is_checked_out(&repository, &self.branch) {
      return Err(format!("{} is checked out here. Switch to {} first.", self.branch, self.base));
    }
    let mut merged = merged_index(&repository, self.branch_tip, self.base_tip)?;
    let conflicts = sides(&merged)?;
    let markers = markers(&self.branch, &self.base);
    let (mut unfinished, mut combined) = (Vec::new(), Vec::new());
    for (file, sides) in &conflicts {
      let Some(model) = sides.model() else { continue };
      match finished(workdir, &self.folder.join(file), &markers)? {
        Some(text) => {
          let id = repository.blob(&text).map_err(message)?;
          combined.push((file.clone(), IndexEntry { id, mode: model.mode, file_size: 0, flags: 0, flags_extended: 0, ..copy(model) }));
        }
        _ => unfinished.push(file.clone()),
      }
    }
    if !unfinished.is_empty() {
      return Err(format!("The conflicts in {} are not resolved yet.", names(&unfinished)));
    }
    for file in conflicts.keys() {
      merged.conflict_remove(file).map_err(message)?;
    }
    for (_, entry) in &combined {
      merged.add(entry).map_err(message)?;
    }
    let tree = merged.write_tree_to(&repository).map_err(message)?;
    let text = format!("Merge {} into {}", self.base, self.branch);
    let id = commit_tree(&repository, path, tree, &[self.branch_tip, self.base_tip], &text)?;
    move_branch(&repository, &self.branch, id, &self.branch_tip.to_string(), &text)?;
    // The commit stands from here on: what goes wrong now is told, not taken back.
    let files: Vec<PathBuf> = combined.into_iter().map(|(file, _)| file).collect();
    let settled = self.settle_folder(&repository, workdir, id, &files).and_then(|()| clear(workdir, &self.folder));
    Ok(settled.err().map(|error| format!("The conflicts were resolved on {}, but the folder was not brought up to date. {error}", self.branch)))
  }

  /// Gives the folder the combined version of the files it still has exactly as the branch had them. Left as they are, they would look
  /// like new work that takes back what the base changed. Files with any other content are somebody's edits and stay.
  fn settle_folder(&self, repository: &Repository, workdir: &Path, merge: Oid, files: &[PathBuf]) -> Result<(), String> {
    if !is_checked_out(repository, &self.base) {
      return Ok(());
    }
    let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
    let (branch, base, after) = (tree(self.branch_tip)?, tree(self.base_tip)?, tree(merge)?);
    let scratch = tempfile::Builder::new().prefix("conflicts-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
    let (folder, result) = (scratch.path().join("folder"), scratch.path().join("result"));
    run(workdir, &folder, "read-tree", [self.base_tip.to_string()])?;
    add_from_folder(workdir, &folder, files)?;
    run(workdir, &result, "read-tree", [merge.to_string()])?;
    let folder = Index::open(&folder).map_err(message)?;
    for file in files {
      let here = in_index(&folder, file);
      // One that is as the base has it follows with the merge into the base.
      if here == in_tree(&branch, file) && here != in_tree(&base, file) && here != in_tree(&after, file) {
        write_merged(workdir, &result, file, true)?;
      }
    }
    Ok(())
  }
}

/// A copy of an index entry, which has no `Clone`.
fn copy(entry: &IndexEntry) -> IndexEntry {
  IndexEntry { path: entry.path.clone(), ..*entry }
}
