//! Where the files of a folder's repository are, for something that has to watch them.

use git2::Repository;
use std::path::{Path, PathBuf};

/// The folders a repository is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryPlaces {
  /// The working tree.
  pub workdir: PathBuf,
  /// The Git folder of this working tree: its index and `HEAD`.
  pub git_dir: PathBuf,
  /// The Git folder shared by all working trees: branches, tags and settings. It is `git_dir` unless this is a linked worktree.
  pub common_dir: PathBuf,
}

/// The places of the repository that holds `folder`, as the system names them; `None` outside a repository with a working tree.
pub fn repository_places(folder: &Path) -> Option<RepositoryPlaces> {
  let repository = Repository::discover(folder).ok()?;
  let real = |path: &Path| path.canonicalize().ok();
  Some(RepositoryPlaces { workdir: real(repository.workdir()?)?, git_dir: real(repository.path())?, common_dir: real(repository.commondir())? })
}
