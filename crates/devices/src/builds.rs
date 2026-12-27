//! The apps a project has built that can be installed: Android packages, and iOS apps built for a simulator.

use std::{
  fs,
  path::{Path, PathBuf},
  time::SystemTime,
};

/// The most builds that are offered, newest first.
const OFFERED: usize = 20;

/// The most folder entries looked at, so that a very large project cannot hold up the answer.
const LOOKED: usize = 40_000;

/// The deepest folder looked into.
const DEPTH: usize = 9;

/// Folders that hold sources and caches, not builds.
const SKIPPED: [&str; 5] = [".git", "node_modules", ".gradle", "Pods", ".cargo"];

/// An app found in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
  /// Below the project, with `/` between the parts.
  pub path: String,
  modified: SystemTime,
}

/// The builds in `project` for Android (`.apk` files) or for iOS (`.app` folders of a simulator build), newest first.
pub fn builds(project: &Path, android: bool) -> Vec<Build> {
  let mut found = Vec::new();
  let mut folders = vec![(PathBuf::new(), 0)];
  let mut looked = 0;
  // Nearer folders first, so that the limit cuts off the deepest ones.
  let mut next = 0;
  while next < folders.len() && looked < LOOKED {
    let (below, depth) = folders[next].clone();
    next += 1;
    for entry in fs::read_dir(project.join(&below)).into_iter().flatten().flatten() {
      looked += 1;
      let name = entry.file_name().to_string_lossy().into_owned();
      // Links are not followed, so that nothing outside the project is found.
      let Ok(kind) = entry.file_type() else { continue };
      let path = below.join(&name);
      let relative = path.to_string_lossy().replace('\\', "/");
      let app = kind.is_dir() && name.ends_with(".app");
      let wanted = if android { kind.is_file() && name.ends_with(".apk") } else { app && relative.contains("iphonesimulator") };
      if wanted {
        let modified = entry.metadata().and_then(|metadata| metadata.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        found.push(Build { path: relative, modified });
      } else if kind.is_dir() && !app && depth < DEPTH && !SKIPPED.contains(&name.as_str()) {
        folders.push((path, depth + 1));
      }
    }
  }
  found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
  found.truncate(OFFERED);
  found
}
