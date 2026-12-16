//! Git LFS: which files a repository keeps outside its history, fetching their contents, and tracking more of them. Everything
//! runs through `git lfs`, a separate program the user installs.

use crate::commit_actions::git;
use std::path::Path;

/// A file kept by LFS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LfsFile {
  pub path: String,
  /// Whether its contents are here; otherwise the working tree holds only the small pointer.
  pub downloaded: bool,
}

/// What LFS says about a repository.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Lfs {
  /// The patterns of `.gitattributes` that LFS handles.
  pub patterns: Vec<String>,
  pub files: Vec<LfsFile>,
}

/// Run `git lfs` and give what it printed; a missing extension is said plainly.
fn run(path: &Path, arguments: &[&str]) -> Result<String, String> {
  let arguments: Vec<&str> = std::iter::once("lfs").chain(arguments.iter().copied()).collect();
  let output = git(path, &arguments)?;
  if output.status.success() {
    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
  }
  let error = String::from_utf8_lossy(&output.stderr);
  Err(if error.contains("is not a git command") {
    "Git LFS is not installed. Install it (for example `brew install git-lfs`), then run `git lfs install`.".into()
  } else {
    error.trim().to_owned()
  })
}

/// The files of `git lfs ls-files`: each line is a short id, `*` (contents here) or `-` (pointer only) and the path.
pub fn parse_lfs_files(listing: &str) -> Vec<LfsFile> {
  listing
    .lines()
    .filter_map(|line| {
      let (_, rest) = line.split_once(' ')?;
      let (mark, path) = rest.split_once(' ')?;
      matches!(mark, "*" | "-").then(|| LfsFile { path: path.to_owned(), downloaded: mark == "*" })
    })
    .collect()
}

/// The patterns in a `.gitattributes` text whose filter is LFS.
pub fn parse_lfs_patterns(attributes: &str) -> Vec<String> {
  attributes
    .lines()
    .filter(|line| !line.trim_start().starts_with('#'))
    .filter_map(|line| {
      let mut words = line.split_whitespace();
      let pattern = words.next()?;
      words.any(|word| word == "filter=lfs").then(|| pattern.to_owned())
    })
    .collect()
}

/// Reads the tracked patterns and files of the repository.
pub fn lfs(path: &Path) -> Result<Lfs, String> {
  let attributes = std::fs::read_to_string(path.join(".gitattributes")).unwrap_or_default();
  Ok(Lfs { patterns: parse_lfs_patterns(&attributes), files: parse_lfs_files(&run(path, &["ls-files"])?) })
}

/// Downloads the contents of the tracked files with the user's own credentials.
pub fn lfs_pull(path: &Path) -> Result<(), String> {
  run(path, &["pull"]).map(|_| ())
}

/// Adds a pattern to what LFS tracks; it edits `.gitattributes`, which the user then commits.
pub fn lfs_track(path: &Path, pattern: &str) -> Result<(), String> {
  let pattern = pattern.trim();
  if pattern.is_empty() {
    return Err("Enter a pattern, for example *.psd.".into());
  }
  run(path, &["track", "--", pattern]).map(|_| ())
}
