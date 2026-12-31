//! What a checkpoint saved and what it could not. Git leaves ignored files out of a snapshot, so a path that the snapshot does not
//! have may still have held a file. Each checkpoint therefore records the names it left out, and a restore removes a file only when
//! the checkpoint shows that there was none.

use git2::{ObjectType, Oid, Repository, Signature, Tree};
use std::path::Path;

/// The message of the commit that holds the names a checkpoint left out.
const MESSAGE: &str = "Checkpoint coverage";

/// The file of that commit which lists them, separated by NUL; a folder ends in `/`.
const ENTRY: &str = "ignored";

/// What a checkpoint has at a path.
pub(crate) enum Saved {
  /// This file.
  File { id: Oid, mode: i32 },
  /// There was no file.
  Absent,
  /// The checkpoint does not tell, so whatever is there now stays.
  Outside,
}

/// A readable message for a libgit2 error.
fn message(error: git2::Error) -> String {
  error.message().to_string()
}

/// The names out of `git status -z` that it marks as ignored.
pub(crate) fn ignored_in(status: &[u8]) -> Vec<u8> {
  status.split(|byte| *byte == 0).filter_map(|record| record.strip_prefix(b"!! ")).collect::<Vec<_>>().join(&0)
}

/// Writes the commit that records `ignored`. The checkpoint takes it as its last parent, which keeps it as long as the checkpoint.
pub(crate) fn record<'a>(repository: &'a Repository, signature: &Signature, ignored: &[u8]) -> Result<git2::Commit<'a>, String> {
  let blob = repository.blob(ignored).map_err(message)?;
  let mut builder = repository.treebuilder(None).map_err(message)?;
  builder.insert(ENTRY, blob, i32::from(git2::FileMode::Blob)).map_err(message)?;
  let tree = repository.find_tree(builder.write().map_err(message)?).map_err(message)?;
  let commit = repository.commit(None, signature, signature, MESSAGE, &tree, &[]).map_err(message)?;
  repository.find_commit(commit).map_err(message)
}

/// The names one checkpoint left out.
pub(crate) struct Coverage {
  /// Lowercased, since a file system may not tell the spellings of a name apart. None for a checkpoint that recorded nothing.
  ignored: Option<Vec<String>>,
}

impl Coverage {
  /// Reads what the checkpoint `commit` recorded. A record that cannot be read is an error, not an empty one.
  pub(crate) fn read(repository: &Repository, commit: Oid) -> Result<Self, String> {
    let commit = repository.find_commit(commit).map_err(message)?;
    let Some(last) = commit.parent_ids().next_back() else { return Ok(Self { ignored: None }) };
    let last = repository.find_commit(last).map_err(message)?;
    // Checkpoints taken before the record was kept have only HEAD as a parent.
    if last.parent_count() != 0 || last.message() != Ok(MESSAGE) {
      return Ok(Self { ignored: None });
    }
    let tree = last.tree().map_err(message)?;
    let entry = tree.get_name(ENTRY).ok_or_else(|| "The checkpoint record is damaged.".to_string())?;
    let blob = repository.find_blob(entry.id()).map_err(message)?;
    let names = blob.content().split(|byte| *byte == 0).filter(|name| !name.is_empty());
    Ok(Self { ignored: Some(names.map(|name| String::from_utf8_lossy(name).to_lowercase()).collect()) })
  }

  /// Whether `name` may have held a file that the checkpoint left out.
  fn left_out(&self, name: &str) -> bool {
    // Git never saves what is inside its own folder.
    if name.split('/').any(|part| part.eq_ignore_ascii_case(".git")) {
      return true;
    }
    let Some(ignored) = &self.ignored else { return true };
    let name = name.to_lowercase();
    ignored.iter().any(|entry| *entry == name || (entry.ends_with('/') && name.starts_with(entry.as_str())))
  }

  /// What the checkpoint with this `tree` has at `name`. The tree is walked part by part, so that only a name that is not listed
  /// counts as missing, and an object that cannot be read stops the restore.
  pub(crate) fn lookup(&self, repository: &Repository, tree: &Tree, root: &Path, name: &str) -> Result<Saved, String> {
    let mut folder = tree.clone();
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
      let Some((id, kind, mode)) = folder.get_name(part).map(|entry| (entry.id(), entry.kind(), entry.filemode())) else { break };
      match (kind, parts.peek()) {
        // A submodule, or a repository inside this one: its files are not in this snapshot.
        (Some(ObjectType::Commit), _) => return Ok(Saved::Outside),
        (Some(ObjectType::Blob), None) => return Ok(Saved::File { id, mode }),
        (Some(ObjectType::Tree), Some(_)) => folder = repository.find_tree(id).map_err(message)?,
        // A folder where a file is asked for, or a file where a folder is: there was no file of this name.
        _ => break,
      }
    }
    // A file that exists only under another spelling of this name may be one the checkpoint has under that spelling.
    if self.left_out(name) || (root.join(name).symlink_metadata().is_ok() && !spelled_on_disk(root, name)?) {
      return Ok(Saved::Outside);
    }
    Ok(Saved::Absent)
  }
}

/// Whether every part of `name` is written on disk exactly as given.
fn spelled_on_disk(root: &Path, name: &str) -> Result<bool, String> {
  let mut folder = root.to_path_buf();
  for part in name.split('/') {
    let mut found = false;
    for entry in std::fs::read_dir(&folder).map_err(|error| error.to_string())? {
      if entry.map_err(|error| error.to_string())?.file_name() == part {
        found = true;
        break;
      }
    }
    if !found {
      return Ok(false);
    }
    folder.push(part);
  }
  Ok(true)
}
