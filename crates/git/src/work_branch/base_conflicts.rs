//! Uncommitted changes of the folder that overlap the new commits of its base, handed out to be combined by hand and taken back
//! by moving the base. The folder keeps its files until every one of them is combined.

use super::{
  aside::combined,
  base::{advance, Combined},
  conflicts::{clear, finished, hand_out, markers, three_way, WORK_FOLDER},
  *,
};

/// The files that keep a base from moving, written out to be combined.
#[derive(Clone, Debug)]
pub struct BaseResolution {
  /// The checked-out branch that is behind `origin`.
  pub base: String,
  /// Where the files to combine are, relative to the repository; each has the path there that it has in the repository.
  pub folder: PathBuf,
  /// The files that hold conflict markers.
  pub marked: Vec<PathBuf>,
  head: Oid,
  target: Oid,
  /// For each marked file: the folder's version that was handed out, and the mode of the combined one.
  seen: Vec<(Version, u32)>,
}

/// The names in the markers of a handed out file.
fn sides_of(base: &str) -> (&'static str, String) {
  ("uncommitted", format!("origin/{base}"))
}

/// Writes the files whose uncommitted changes overlap what `origin` changed in `base` into a folder of their own. No branch, no
/// index and none of the project's files change. `None` when nothing has to be combined by hand, and an error for files that
/// cannot be: staged ones, removed ones and those that are no text.
pub fn prepare_base_resolution(path: &Path, base: &str) -> Result<Option<BaseResolution>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  if !is_checked_out(&repository, base) {
    return Ok(None);
  }
  crate::operation::require_idle(&repository)?;
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let target = repository.find_reference(&format!("refs/remotes/origin/{base}")).and_then(|reference| reference.peel_to_commit()).map_err(message)?;
  let (old, new) = (head.tree().map_err(message)?, target.tree().map_err(message)?);
  let files = changed_files(&repository, &old, &new)?;

  // What the folder holds now, read the same way the move reads it.
  let scratch = tempfile::Builder::new().prefix("base-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
  let folder = scratch.path().join("folder");
  run(workdir, &folder, "read-tree", [head.id().to_string()])?;
  add_from_folder(workdir, &folder, &files)?;
  let folder = Index::open(&folder).map_err(message)?;
  let staged = repository.index().map_err(message)?;

  let names = sides_of(base);
  let text = |version: Version| match version {
    // A link or a submodule is one value, of which nothing can be combined.
    Some((_, mode)) if mode & 0o170000 != 0o100000 => Ok(None),
    Some((id, _)) => repository.find_blob(id).map(|blob| (!blob.is_binary()).then(|| blob.content().to_vec())).map_err(message),
    None => Ok(Some(Vec::new())),
  };
  let (mut copies, mut marked, mut seen, mut blocked) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
  for file in &files {
    let (before, after) = (in_tree(&old, file), in_tree(&new, file));
    let (here, stage) = (in_index(&folder, file), in_index(&staged, file));
    if stage != before && !(stage == after && here == after) {
      blocked.push(file.clone());
      continue;
    }
    if here == after || here == before || combined(&repository, before, here, after)?.is_some() {
      continue;
    }
    let (Some(ours), Some(theirs)) = (here, after) else {
      blocked.push(file.clone());
      continue;
    };
    match (text(before)?, text(here)?, text(after)?) {
      (Some(ancestor), Some(mine), Some(incoming)) => {
        copies.push((file, three_way(&ancestor, &mine, &incoming, (names.0, &names.1))?));
        marked.push(file.clone());
        let mode = if before.is_some_and(|(_, mode)| mode == ours.1) { theirs.1 } else { ours.1 };
        seen.push((here, mode));
      }
      _ => blocked.push(file.clone()),
    }
  }
  if !blocked.is_empty() {
    let listed: Vec<_> = blocked.iter().map(|file| file.display().to_string()).collect();
    return Err(format!("These files are staged, removed or not text, so settle them yourself first: {}", listed.join(", ")));
  }
  if marked.is_empty() {
    return Ok(None);
  }
  // Two dots are no part of a branch name, so this folder is never the one of a branch.
  let place = Path::new(WORK_FOLDER).join(format!("update..{}", base.replace('/', "-")));
  hand_out(workdir, &place, copies)?;
  Ok(Some(BaseResolution { base: base.to_owned(), folder: place, marked, head: head.id(), target: target.id(), seen }))
}

impl BaseResolution {
  /// Moves the base forward with the combined files, which stay uncommitted. Nothing changes while a file still has markers, and
  /// when the base, `origin` or one of the files changed since they were handed out.
  pub fn publish(&self, path: &Path) -> Result<MovedWork, String> {
    let repository = Repository::discover(path).map_err(message)?;
    let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
    let names = sides_of(&self.base);
    let markers = markers(names.0, &names.1);
    let (mut files, mut unfinished) = (HashMap::new(), Vec::new());
    for (file, (seen, mode)) in self.marked.iter().zip(&self.seen) {
      match finished(workdir, &self.folder.join(file), &markers)? {
        Some(text) => {
          files.insert(file.clone(), (*seen, Some((repository.blob(&text).map_err(message)?, *mode))));
        }
        None => unfinished.push(file.display().to_string()),
      }
    }
    if !unfinished.is_empty() {
      return Err(format!("The conflicts in {} are not resolved yet.", unfinished.join(", ")));
    }
    let moved = advance(path, &self.base, Some(&Combined { head: self.head, target: self.target, files }))?;
    // Copies that are still needed for another try stay.
    if moved.kept.is_empty() {
      clear(workdir, &self.folder)?;
    }
    Ok(moved)
  }
}
