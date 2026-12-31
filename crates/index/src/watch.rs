//! Keeping a project's index current from the filesystem's own events. Events are collected between two looks and handled together;
//! only the folders they touch are read again. When the system says it lost events, or ignore rules change, the whole tree is walked.

use crate::ProjectIndex;
use notify::{event::Flag, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::{
  collections::{BTreeSet, HashSet},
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

/// What a batch of events touched, so that only that is read again. Ordered from the least to the most to read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Touched {
  /// Nothing a person sees: build output below an ignored folder, Git's object and lock files.
  #[default]
  Nothing,
  /// Only what the folder tree lists: an empty folder, or an ignored entry. Git's status cannot differ.
  Tree,
  /// A file Git may report, or Git's own state: the status has to be read again.
  Repository,
}

/// Watches one project and owns its index.
pub struct ProjectWatcher {
  /// The project folder as the system names it in events.
  real: PathBuf,
  index: ProjectIndex,
  cache: PathBuf,
  events: mpsc::Receiver<notify::Result<notify::Event>>,
  /// Folders found to be left out by the ignore rules, so that what a build writes below them costs no look at the disk.
  ignored: HashSet<PathBuf>,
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
    Ok(Self { real, index, cache: cache.to_path_buf(), events, ignored: HashSet::new(), _watcher: watcher })
  }

  /// The index as of the last look.
  pub fn index(&self) -> &ProjectIndex {
    &self.index
  }

  /// Handle everything that arrived since the last call. Returns what it touched.
  pub fn drain(&mut self) -> Touched {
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

  /// Bring the index up to date with a batch. Changes below ignored folders, such as a build writing its output, report nothing.
  pub fn apply(&mut self, batch: Batch) -> Touched {
    let mut rescan = batch.rescan;
    let mut repository = false;
    let mut folders = BTreeSet::new();
    // The first folder below a listed one that an event names: either new, or ignored.
    let mut unlisted = BTreeSet::new();
    // An event named a listed file. Its size and time may be as before (its permissions changed), but Git can still see it.
    let mut listed = false;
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
      if relative.ancestors().skip(1).any(|folder| self.ignored.contains(folder)) {
        continue;
      }
      let parent = relative.parent().unwrap_or(Path::new(""));
      let Some(folder) = self.index.known_folder(parent) else { continue };
      // Only the rules of a listed folder count: builds write their own `.gitignore` files into ignored output folders, and a new
      // folder is read with its rules anyway.
      rescan |= folder == parent && relative.file_name().is_some_and(|name| name == ".gitignore");
      if let Some(below) = relative.strip_prefix(&folder).ok().filter(|_| folder != parent).and_then(|rest| rest.components().next()) {
        unlisted.insert(folder.join(below));
      }
      listed |= self.index.lists(relative);
      folders.insert(folder);
    }
    let measured = std::env::var_os("WS_PERF_PROJECT").is_some() && !batch.paths.is_empty();
    let started = measured.then(std::time::Instant::now);
    // A folder that appears, goes or gains an ignored entry changes the tree even when no listed file does.
    let touched_folders = !folders.is_empty();
    let read = if rescan {
      // The rules may be different now.
      self.ignored.clear();
      let fresh = ProjectIndex::scan(self.index.root());
      let read = if fresh == self.index { Touched::Nothing } else { Touched::Repository };
      self.index = fresh;
      read
    } else {
      // Every folder is read, also after one already reported a change.
      let read = folders.iter().fold(Touched::Nothing, |read, folder| self.index.reread(folder).max(read));
      // A folder that is still not listed after its parent was read is ignored.
      for folder in unlisted {
        if self.index.known_folder(&folder).as_ref() != Some(&folder) && self.index.root().join(&folder).is_dir() {
          self.ignored.insert(folder);
        }
      }
      read
    };
    if read != Touched::Nothing {
      // The index is only a cache: a failed save means the next opening walks the tree.
      let _ = self.index.save(&self.cache);
    }
    if let Some(started) = started {
      eprintln!("WATCH paths={} folders={} rescan={rescan} work_us={}", batch.paths.len(), folders.len(), started.elapsed().as_micros());
    }
    // A new ignore rule or lost events can change the status of files the index does not list.
    // Git does not track folders, so a change of the listed ones alone leaves the status as it was.
    if rescan || repository || listed || read == Touched::Repository {
      Touched::Repository
    } else if touched_folders {
      Touched::Tree
    } else {
      Touched::Nothing
    }
  }
}
