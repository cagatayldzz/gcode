//! Watching a Git folder that lies outside the watched project: that of a linked worktree or a submodule.

use crate::Touched;
use notify::{event::Flag, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::{
  path::{Path, PathBuf},
  sync::mpsc,
};

/// Reports changes of a repository's state that no change of a file in its working tree shows.
pub struct GitWatcher {
  /// The folder shared by the repository's working trees.
  common: PathBuf,
  /// The folder of the watched working tree.
  own: PathBuf,
  events: mpsc::Receiver<notify::Result<notify::Event>>,
  /// Watching stops when this is dropped.
  _watcher: RecommendedWatcher,
}

impl GitWatcher {
  /// Start watching `common`, which holds `own` or is it. Both are named as the system names them in events.
  pub fn start(common: &Path, own: &Path) -> notify::Result<Self> {
    let (sender, events) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(sender)?;
    watcher.watch(common, RecursiveMode::Recursive)?;
    Ok(Self { common: common.to_path_buf(), own: own.to_path_buf(), events, _watcher: watcher })
  }

  /// Handle everything that arrived since the last call. Returns what it touched.
  pub fn drain(&mut self) -> Touched {
    let mut touched = Touched::Nothing;
    while let Ok(event) = self.events.try_recv() {
      match event {
        Ok(event) if event.kind.is_access() => {}
        Ok(event) => {
          if event.attrs.flag() == Some(Flag::Rescan) || event.paths.iter().any(|path| git_state(&self.common, &self.own, path)) {
            touched = Touched::Repository;
          }
        }
        // Events that cannot be trusted may have hidden anything.
        Err(_) => touched = Touched::Repository,
      }
    }
    touched
  }
}

/// Whether a changed `path` below the shared Git folder `common` can change what the working tree of `own` shows.
pub fn git_state(common: &Path, own: &Path, path: &Path) -> bool {
  let Ok(relative) = path.strip_prefix(common) else { return false };
  let first = relative.components().next().map(|part| part.as_os_str());
  // Objects, logs and lock files come and go while nothing a person sees changes.
  if first.is_some_and(|first| first == "objects" || first == "logs") || relative.extension().is_some_and(|extension| extension == "lock") {
    return false;
  }
  if common == own || path.starts_with(own) {
    return true;
  }
  // The index and `HEAD` at the top are the main working tree's, and each folder below `worktrees` belongs to its own.
  !first.is_some_and(|first| first == "worktrees" || first == "index" || first == "HEAD")
}
