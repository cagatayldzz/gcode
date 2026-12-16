//! Keeping a project's index current from the filesystem's own events. Events are collected between two looks and handled together;
//! only the folders they touch are read again. When the system says it lost events, or ignore rules change, the whole tree is walked.

use crate::ProjectIndex;
use notify::{event::Flag, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::{
  collections::BTreeSet,
  path::{Path, PathBuf},
  sync::mpsc,
};

/// What arrived since the last look.
#[derive(Debug, Default)]
pub struct Batch {
  /// The changed paths, each once however often it changed.
  pub paths: BTreeSet<PathBuf>,
  /// Events were lost or cannot be trusted.
  pub rescan: bool,
}

/// Watches one project and owns its index.
pub struct ProjectWatcher {
  /// The project folder as the system names it in events.
  real: PathBuf,
  index: ProjectIndex,
  cache: PathBuf,
  events: mpsc::Receiver<notify::Result<notify::Event>>,
  /// Watching stops when this is dropped.
  _watcher: RecommendedWatcher,
}

impl ProjectWatcher {
  /// Start watching `root`, then open its index, so that nothing that changes in between is missed.
  pub fn start(cache: &Path, root: &Path) -> notify::Result<Self> {
    let real = root.canonicalize().map_err(notify::Error::io)?;
    let (sender, events) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(sender)?;
    watcher.watch(&real, RecursiveMode::Recursive)?;
    let index = ProjectIndex::open(cache, root).index;
    Ok(Self { real, index, cache: cache.to_path_buf(), events, _watcher: watcher })
  }

  /// The index as of the last look.
  pub fn index(&self) -> &ProjectIndex {
    &self.index
  }

  /// Handle everything that arrived since the last call. Returns whether the files or the repository changed.
  pub fn drain(&mut self) -> bool {
    let mut batch = Batch::default();
    while let Ok(event) = self.events.try_recv() {
      match event {
        Ok(event) if event.kind.is_access() => {}
        Ok(event) => {
          batch.rescan |= event.attrs.flag() == Some(Flag::Rescan);
          batch.paths.extend(event.paths);
        }
        Err(_) => batch.rescan = true,
      }
    }
    self.apply(batch)
  }

  /// Bring the index up to date with a batch. Changes of ignored files, such as a build writing its output, report nothing.
  pub fn apply(&mut self, batch: Batch) -> bool {
    let mut rescan = batch.rescan;
    let mut repository = false;
    let mut folders = BTreeSet::new();
    for path in &batch.paths {
      let Ok(relative) = path.strip_prefix(&self.real).or_else(|_| path.strip_prefix(self.index.root())) else { continue };
      let mut parts = relative.components().map(|part| part.as_os_str());
      if parts.next().is_some_and(|first| first == ".git") {
        // Objects, logs and lock files come and go while nothing a person sees changes.
        let noise =
          parts.next().is_some_and(|next| next == "objects" || next == "logs") || relative.extension().is_some_and(|extension| extension == "lock");
        rescan |= relative.ends_with("info/exclude");
        repository |= !noise;
        continue;
      }
      rescan |= relative.file_name().is_some_and(|name| name == ".gitignore");
      if let Some(folder) = self.index.known_folder(relative.parent().unwrap_or(Path::new(""))) {
        folders.insert(folder);
      }
    }
    let changed = if rescan {
      let fresh = ProjectIndex::scan(self.index.root());
      let changed = fresh != self.index;
      self.index = fresh;
      changed
    } else {
      // Every folder is read, also after one already reported a change.
      folders.iter().fold(false, |changed, folder| self.index.reread(folder) | changed)
    };
    if changed {
      // The index is only a cache: a failed save means the next opening walks the tree.
      let _ = self.index.save(&self.cache);
    }
    changed || repository || batch.rescan
  }
}
