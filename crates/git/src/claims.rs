//! Who changed what in a folder that several conversations share. The folder is looked at after each step of a conversation, and what
//! differs from the look before is that conversation's part. Parts are put on its branch without the rest of the file.

use crate::commit::run;
use crate::work_branch::{changed_files, in_tree, message, Version};
use git2::{build::TreeUpdateBuilder, merge_file, FileMode, MergeFileInput, Oid, Repository, Tree};
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  fs, io,
  path::{Path, PathBuf},
};

/// The mode of a submodule, whose content is not in this repository.
const SUBMODULE: u32 = 0o160000;

/// One change of one file: what it held before and after. `None` is a file that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
  /// Relative to the repository.
  pub file: PathBuf,
  pub before: Version,
  pub after: Version,
}

/// A folder as it was last seen. What each conversation changed is taken out of the difference as soon as it is known.
pub struct FolderWatch {
  workdir: PathBuf,
  /// Holds an index of its own, which stays: only files that changed since the last look are read again.
  scratch: tempfile::TempDir,
  seen: Oid,
  head: Option<Oid>,
  /// The files that claims handed out as gone, with what each held, so that one that comes back unchanged is noticed.
  removed: HashMap<PathBuf, Version>,
  /// The removals that turned out to be passing ones and were not taken back yet.
  restored: Vec<Part>,
}

// Looking at the folder and handing out the differences.
impl FolderWatch {
  /// Starts with the folder as it is now: nothing in it belongs to anybody who claims later.
  pub fn begin(path: &Path) -> Result<Self, String> {
    let repository = Repository::discover(path).map_err(message)?;
    let workdir = repository.workdir().ok_or("The repository has no working folder.")?.to_path_buf();
    // Outside the repository, so that an app that is ended leaves nothing in it.
    let scratch = tempfile::Builder::new().prefix("folder-watch-").tempdir().map_err(|error| error.to_string())?;
    let index = scratch.path().join("index");
    match fs::copy(repository.path().join("index"), &index) {
      Ok(_) => {}
      Err(error) if error.kind() == io::ErrorKind::NotFound => {
        run(&workdir, &index, "read-tree", ["--empty"])?;
      }
      Err(error) => return Err(format!("Could not copy Git's index: {error}")),
    }
    let mut watch = Self { workdir, scratch, seen: Oid::ZERO_SHA1, head: None, removed: HashMap::new(), restored: Vec::new() };
    (watch.seen, watch.head) = watch.look(&repository)?;
    Ok(watch)
  }

  /// The top folder of the repository.
  pub fn root(&self) -> &Path {
    &self.workdir
  }

  /// Writes what the folder holds as a tree and returns it with the current commit. The user's index is not touched.
  fn look(&self, repository: &Repository) -> Result<(Oid, Option<Oid>), String> {
    let index = self.scratch.path().join("index");
    run(&self.workdir, &index, "add", ["--all"])?;
    let output = run(&self.workdir, &index, "write-tree", [] as [&str; 0])?;
    let tree = Oid::from_str(String::from_utf8_lossy(&output.stdout).trim()).map_err(message)?;
    Ok((tree, repository.head().ok().and_then(|head| head.target())))
  }

  /// Counts these files (relative to the repository) as seen the way they are now, after the app itself changed them, so that no
  /// conversation is given that change.
  pub fn forget(&mut self, files: &[PathBuf]) -> Result<(), String> {
    let repository = Repository::open(&self.workdir).map_err(message)?;
    let (now, _) = self.look(&repository)?;
    let (old, new) = (repository.find_tree(self.seen).map_err(message)?, repository.find_tree(now).map_err(message)?);
    self.seen = updated(&repository, &old, files.iter().map(|file| (file.as_path(), in_tree(&new, file))))?;
    Ok(())
  }

  /// The removals handed out earlier whose files are back as they were, such as of a folder that a command emptied and wrote
  /// again. They changed nothing, so whoever was given them has to let them go.
  pub fn take_restored(&mut self) -> Vec<Part> {
    std::mem::take(&mut self.restored)
  }

  /// Looks for removed files that are back without claiming anything else, for when no further claim may come.
  pub fn look_for_restored(&mut self) -> Result<(), String> {
    if self.removed.is_empty() {
      return Ok(());
    }
    let repository = Repository::open(&self.workdir).map_err(message)?;
    let (now, _) = self.look(&repository)?;
    let (old, new) = (repository.find_tree(self.seen).map_err(message)?, repository.find_tree(now).map_err(message)?);
    let back: Vec<(PathBuf, Version)> =
      self.removed.iter().filter(|(file, held)| in_tree(&new, file) == **held).map(|(file, held)| (file.clone(), *held)).collect();
    self.seen = updated(&repository, &old, back.iter().map(|(file, held)| (file.as_path(), *held)))?;
    for (file, held) in back {
      self.removed.remove(&file);
      self.restored.push(Part { file, before: held, after: None });
    }
    Ok(())
  }

  /// Takes what changed since the last look: in `file` (absolute) only, or everywhere when a command ran that names no file. What is
  /// left stays for whoever made it.
  pub fn claim(&mut self, file: Option<&Path>) -> Result<Vec<Part>, String> {
    let repository = Repository::open(&self.workdir).map_err(message)?;
    let (now, head) = self.look(&repository)?;
    let (old, new) = (repository.find_tree(self.seen).map_err(message)?, repository.find_tree(now).map_err(message)?);
    let mut landed = None;
    if head != self.head {
      let on_top = match (self.head, head) {
        (Some(before), Some(after)) => repository.graph_descendant_of(after, before).map_err(message)?,
        _ => false,
      };
      // A switched branch changes files that nobody worked on.
      if !on_top {
        (self.seen, self.head) = (now, head);
        return Ok(Vec::new());
      }
      // Commits that arrived, by a merge or a pull, brought their files along.
      landed = head.map(|head| repository.find_commit(head).and_then(|commit| commit.tree())).transpose().map_err(message)?;
    }
    let wanted = file.map(|file| relative(&self.workdir, file));
    let (mut claimed, mut settled) = (Vec::new(), Vec::new());
    for file in changed_files(&repository, &old, &new)? {
      let part = Part { before: in_tree(&old, &file), after: in_tree(&new, &file), file };
      let arrived = landed.as_ref().is_some_and(|landed| in_tree(landed, &part.file) == part.after);
      let nested = [part.before, part.after].into_iter().flatten().any(|(_, mode)| mode == SUBMODULE);
      // A file that is back as it was before its removal is nobody's new file, whichever call brought it back.
      let back = part.before.is_none() && part.after.is_some() && self.removed.get(&part.file) == Some(&part.after);
      if back {
        self.removed.remove(&part.file);
        self.restored.push(Part { file: part.file.clone(), before: part.after, after: None });
        settled.push(part);
      } else if arrived || nested {
        settled.push(part);
      } else if wanted.as_ref().is_none_or(|wanted| wanted.as_ref() == Some(&part.file)) {
        settled.push(part.clone());
        // Only the last removal of a file can still be undone.
        match part.after {
          None => self.removed.insert(part.file.clone(), part.before),
          Some(_) => self.removed.remove(&part.file),
        };
        claimed.push(part);
      }
    }
    self.seen = if wanted.is_none() { now } else { updated(&repository, &old, settled.iter().map(|part| (part.file.as_path(), part.after)))? };
    self.head = head;
    Ok(claimed)
  }
}

/// How many lines a file gained and lost between two versions, named by their object ids in the repository at `root`. A missing
/// version is a file that is not there; a binary file has no lines.
pub fn version_line_counts(root: &Path, before: Option<&str>, after: Option<&str>) -> Result<(usize, usize), String> {
  let repository = Repository::open(root).map_err(message)?;
  let content = |id: Option<&str>| -> Result<Vec<u8>, String> {
    let Some(id) = id else { return Ok(Vec::new()) };
    let blob = Oid::from_str(id).and_then(|id| repository.find_blob(id)).map_err(message)?;
    Ok(blob.content().to_vec())
  };
  let (old, new) = (content(before)?, content(after)?);
  let patch = git2::Patch::from_buffers(&old, None, &new, None, None).map_err(message)?;
  let (_, added, removed) = patch.line_stats().map_err(message)?;
  Ok((added, removed))
}

/// The unified diff of one file between two versions, named by their object ids in the repository at `root`, with the whole file as
/// context. `file` is relative to the repository and a missing version is a file that is not there. It reads neither the folder nor
/// a commit, so it still shows a change after that was committed.
pub fn version_diff(root: &Path, file: &Path, before: Option<&str>, after: Option<&str>) -> Result<String, String> {
  let repository = Repository::open(root).map_err(message)?;
  let empty = repository.treebuilder(None).and_then(|builder| builder.write()).and_then(|id| repository.find_tree(id)).map_err(message)?;
  // Each side is a tree of this one file, so that Git writes the headers of a new or a deleted file itself.
  let side = |id: Option<&str>| -> Result<Tree, String> {
    let version = id.map(|id| Oid::from_str(id).map(|id| (id, 0o100644))).transpose().map_err(message)?;
    let tree = updated(&repository, &empty, std::iter::once((file, version)))?;
    repository.find_tree(tree).map_err(message)
  };
  let mut options = git2::DiffOptions::new();
  options.context_lines(crate::WHOLE_FILE);
  let diff = repository.diff_tree_to_tree(Some(&side(before)?), Some(&side(after)?), Some(&mut options)).map_err(message)?;
  crate::patch_text(&diff)
}

/// How many lines the changes in `parts` still add to and remove from the current commit, file by file, so that what others left in
/// the same files is not counted. The parts of a file are taken in their order; their modes are not looked at. `None` is a file whose
/// changes cannot be told apart from lines the commit lacks, or whose versions can no longer be read.
pub fn part_line_counts(root: &Path, parts: &[Part]) -> Result<HashMap<PathBuf, Option<(usize, usize)>>, String> {
  let repository = Repository::open(root).map_err(message)?;
  // Before the first commit there is no tree, so every file starts as not there.
  let head = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let mut files: BTreeMap<&Path, Vec<&Part>> = BTreeMap::new();
  for part in parts {
    files.entry(&part.file).or_default().push(part);
  }
  let count = |file: &Path, parts: Vec<&Part>| -> Option<(usize, usize)> {
    let committed = head.as_ref().and_then(|tree| in_tree(tree, file));
    // One mode for all versions, so that only contents decide how they combine.
    let mode = committed.map_or(0o100644, |(_, mode)| mode);
    let level = |version: Version| version.map(|(id, _)| (id, mode));
    let mut now = committed;
    for part in parts {
      let part = Part { file: part.file.clone(), before: level(part.before), after: level(part.after) };
      now = combine(&repository, &part, now).ok()??;
    }
    let id = |version: Version| version.map(|(id, _)| id.to_string());
    version_line_counts(root, id(committed).as_deref(), id(now).as_deref()).ok()
  };
  Ok(files.into_iter().map(|(file, parts)| (file.to_owned(), count(file, parts))).collect())
}

/// The path of a file in the repository, also when it was named through a link; `None` outside it.
fn relative(root: &Path, file: &Path) -> Option<PathBuf> {
  if let Ok(inside) = file.strip_prefix(root) {
    return Some(inside.to_owned());
  }
  // The file itself may be gone or be a link, so only its folder is resolved.
  let place = file.parent()?.canonicalize().ok()?.join(file.file_name()?);
  place.strip_prefix(root.canonicalize().ok()?).ok().map(Path::to_owned)
}

/// A tree with other versions of some files.
pub(crate) fn updated<'a>(repository: &Repository, tree: &Tree, files: impl Iterator<Item = (&'a Path, Version)>) -> Result<Oid, String> {
  let mut builder = TreeUpdateBuilder::new();
  let mut any = false;
  for (file, version) in files {
    any = true;
    match version {
      Some((id, mode)) => {
        let mode = match mode {
          0o100755 => FileMode::BlobExecutable,
          0o120000 => FileMode::Link,
          SUBMODULE => FileMode::Commit,
          _ => FileMode::Blob,
        };
        builder.upsert(file, id, mode).map_err(message)?;
      }
      None if tree.get_path(file).is_ok() => {
        builder.remove(file).map_err(message)?;
      }
      None => {}
    }
  }
  if any {
    builder.create_updated(repository, tree).map_err(message)
  } else {
    Ok(tree.id())
  }
}

/// One change made to another version of the file; `None` when it cannot be told apart from what that version lacks.
fn combine(repository: &Repository, part: &Part, now: Version) -> Result<Option<Version>, String> {
  if now == part.before {
    return Ok(Some(part.after));
  }
  if now == part.after {
    return Ok(Some(now));
  }
  let (Some(before), Some(here), Some(after)) = (part.before, now, part.after) else { return Ok(None) };
  // A link is one value, of which nothing can be combined.
  if [before, here, after].iter().any(|(_, mode)| mode & 0o170000 != 0o100000) {
    return Ok(None);
  }
  let blob = |(id, _): (Oid, u32)| repository.find_blob(id).map_err(message);
  let blobs = [blob(before)?, blob(here)?, blob(after)?];
  if blobs.iter().any(|blob| blob.is_binary()) {
    return Ok(None);
  }
  let [ancestor, ours, theirs] = blobs.each_ref().map(|blob| {
    let mut input = MergeFileInput::new();
    input.content(blob.content());
    input
  });
  let merged = merge_file(&ancestor, &ours, &theirs, None).map_err(message)?;
  if !merged.is_automergeable() {
    return Ok(None);
  }
  let mode = if before.1 == after.1 { here.1 } else { after.1 };
  Ok(Some(Some((repository.blob(merged.content()).map_err(message)?, mode))))
}

/// Makes the changes to the files of `tree`, in their order. Returns the new tree and the files left as they were, because a change
/// builds on lines the tree does not have.
pub(crate) fn apply(repository: &Repository, tree: &Tree, parts: &[Part]) -> Result<(Oid, Vec<PathBuf>), String> {
  let mut files: BTreeMap<&Path, Version> = BTreeMap::new();
  let mut tangled: HashSet<&Path> = HashSet::new();
  for part in parts.iter().filter(|part| !part.file.as_os_str().is_empty()) {
    let file = part.file.as_path();
    if tangled.contains(file) {
      continue;
    }
    let now = files.get(file).copied().unwrap_or_else(|| in_tree(tree, file));
    match combine(repository, part, now)? {
      Some(version) => {
        files.insert(file, version);
      }
      None => {
        tangled.insert(file);
      }
    }
  }
  let id = updated(repository, tree, files.into_iter().filter(|(file, _)| !tangled.contains(file)))?;
  let mut tangled: Vec<PathBuf> = tangled.into_iter().map(Path::to_owned).collect();
  tangled.sort();
  Ok((id, tangled))
}
