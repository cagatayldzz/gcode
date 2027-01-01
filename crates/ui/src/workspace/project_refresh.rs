//! Reading a project's files and Git state in the background and folding bursts of requests into one.

use super::*;
use std::collections::HashSet;

/// How long filesystem events are collected before they are handled together.
const WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(300);

/// Everything watched for the window: the project's folder and what its [`crate::refresh_gate::WatchPlan`] adds.
struct Watching {
  project: ws_index::ProjectWatcher,
  folders: Vec<ws_index::ProjectWatcher>,
  git_folders: Vec<ws_index::GitWatcher>,
  /// Events report every change, so the timer may leave the working tree alone.
  covers: bool,
}

// All of it is started and read together.
impl Watching {
  /// Starts watching, off the interface thread. `None` when the project's own folder cannot be watched; its index is opened
  /// anyway. A further watcher that fails only leaves the timer reading.
  fn start(root: &Path, added: &[PathBuf]) -> Option<Self> {
    let cache = ws_storage::index_dir();
    let failed = |folder: &Path, error| ws_activity::error("index", || format!("Could not watch {}: {error}", folder.display()));
    let project = match ws_index::ProjectWatcher::start(&cache, root) {
      Ok(project) => project,
      Err(error) => {
        failed(root, error);
        ws_index::ProjectIndex::open(&cache, root);
        return None;
      }
    };
    let plan = crate::refresh_gate::watch_plan(root, added, std::env::home_dir().as_deref());
    let mut watching = Self { project, folders: Vec::new(), git_folders: Vec::new(), covers: plan.is_some() };
    let plan = plan.unwrap_or_default();
    for folder in &plan.folders {
      match ws_index::ProjectWatcher::start(&cache, folder) {
        Ok(watcher) => watching.folders.push(watcher),
        Err(error) => {
          failed(folder, error);
          watching.covers = false;
        }
      }
    }
    for (common, own) in &plan.git_folders {
      match ws_index::GitWatcher::start(common, own) {
        Ok(watcher) => watching.git_folders.push(watcher),
        Err(error) => {
          failed(common, error);
          watching.covers = false;
        }
      }
    }
    Some(watching)
  }

  /// The most that anything watched was touched since the last call.
  fn drain(&mut self) -> ws_index::Touched {
    let folders = self.folders.iter_mut().fold(self.project.drain(), |touched, watcher| touched.max(watcher.drain()));
    self.git_folders.iter_mut().fold(folders, |touched, watcher| touched.max(watcher.drain()))
  }
}

impl Workspace {
  /// Makes the index of the open project ready in the background and keeps it current from the filesystem's events, showing what
  /// changed as it happens. Replacing the task stops watching the project being left. Where watching is not possible, the periodic
  /// refresh still finds the changes.
  pub(crate) fn warm_index(&mut self, cx: &mut Context<Self>) {
    self.watched = false;
    let Some(root) = self.projects.active.clone() else {
      self.index_task = Task::ready(());
      // With no project there is nothing to index, so a launch does not wait for it.
      crate::startup::mark("index");
      return;
    };
    let added = self.added_folders().to_vec();
    let work = cx.background_executor().spawn(async move { Watching::start(&root, &added) });
    self.index_task = cx.spawn(async move |this, cx| {
      let built = work.await;
      // A failed watcher still opened the index, so either way this part of the launch is over.
      crate::startup::mark("index");
      let Some(mut watcher) = built else { return };
      let watching = this.update(cx, |this, _| {
        this.watched = watcher.covers;
        // What changed before the watching began was not reported, so the last read cannot be relied on.
        this.full_read = None;
      });
      if watching.is_err() {
        return;
      }
      // A build or a checkout that keeps writing must not keep the repository being read. The folder tree has a throttle of its
      // own, so that writes which only concern the tree never hold back or cause a status read.
      let mut throttle = crate::refresh_gate::ChangeThrottle::default();
      let mut tree_throttle = crate::refresh_gate::ChangeThrottle::default();
      loop {
        // Events that arrive within one interval are handled as one change.
        cx.background_executor().timer(WATCH_INTERVAL).await;
        let (returned, touched) = cx
          .background_executor()
          .spawn(async move {
            let touched = watcher.drain();
            (watcher, touched)
          })
          .await;
        watcher = returned;
        let alive = this.update(cx, |this, cx| {
          let now = cx.background_executor().now();
          let status = throttle.poll(touched == ws_index::Touched::Repository, now);
          let tree = tree_throttle.poll(touched == ws_index::Touched::Tree, now);
          if status {
            this.refresh_in_background(cx);
          } else if tree {
            this.probe_repository(cx);
          }
        });
        if alive.is_err() {
          break;
        }
      }
    });
  }

  /// Shows what a change made (a file moved or deleted, a branch renamed, a merge) without waiting for the Git status: the folder tree is
  /// read at once and the status follows from the background.
  pub(super) fn refresh_after_change(&mut self, cx: &mut Context<Self>) {
    self.reload_rows(cx);
    self.refresh_with_explorer_reveal(None, cx);
  }

  /// Reads only the folder tree again, off the interface thread, for a folder that was opened or closed: it needs neither the Git status
  /// (which takes long in a repository with many changes) nor to wait for it. The chevron turns at once; the rows follow.
  pub(super) fn reload_rows(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let expanded = self.expanded.clone();
    let folders = self.added_folders().to_vec();
    let work = cx.background_executor().spawn({
      let (root, folders, expanded) = (root.clone(), folders.clone(), expanded.clone());
      async move { explorer::window_rows(&root, &folders, &expanded) }
    });
    cx.spawn(async move |this, cx| {
      let rows = work.await;
      let _ = this.update(cx, |this, cx| {
        // Another folder may have been opened or closed, or the project changed, while this was reading: that read is the one that counts.
        if this.projects.active.as_ref() == Some(&root) && this.expanded == expanded && this.added_folders() == folders && this.rows != rows {
          this.rows = rows;
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Finds the projects whose folder was deleted or moved, off the interface thread. They stay in the list: opening one shows what can be
  /// done (locate the folder, clone it again, remove the project). A project whose folder came back is shown again.
  pub(super) fn sync_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.syncing || self.projects.projects.is_empty() {
      return;
    }
    self.syncing = true;
    let list = self.projects.clone();
    let work = cx.background_executor().spawn(async move { list.missing_paths() });
    cx.spawn_in(window, async move |this, cx| {
      let missing: HashSet<PathBuf> = work.await.into_iter().collect();
      let _ = this.update_in(cx, |this, window, cx| {
        this.syncing = false;
        if this.missing_projects == missing {
          return;
        }
        let returned = this.projects.active.as_ref().is_some_and(|root| this.missing_projects.contains(root) && !missing.contains(root));
        this.missing_projects = missing;
        if returned {
          this.refresh_after_change(cx);
          this.ensure_shown_terminal(window, cx);
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Reads the repository and the folder tree off the interface thread and shows them only if they changed.
  pub(super) fn refresh_in_background(&mut self, cx: &mut Context<Self>) {
    self.refresh_with_explorer_reveal(None, cx);
  }

  /// A refresh nobody's change asked for (the timer, coming back to the window). It walks the working tree only when that could
  /// show something new: see [`crate::refresh_gate::full_read_due`]. Otherwise the cheap parts alone are read.
  pub(super) fn refresh_if_due(&mut self, trusted_for: std::time::Duration, cx: &mut Context<Self>) {
    let root = self.projects.active.as_ref();
    let age = self.full_read.as_ref().filter(|(read, _)| Some(read) == root).map(|(_, at)| at.elapsed());
    // A read that failed is tried again, and a list hidden behind a loader is waiting for its read.
    let unfinished = self.history_error.is_some() || self.settling.is_some() || self.git.as_ref().is_some_and(|git| git.problem().is_some());
    if unfinished || crate::refresh_gate::full_read_due(self.watched, age, trusted_for) {
      self.refresh_in_background(cx);
    } else {
      self.probe_repository(cx);
    }
  }

  /// Reads what costs little: the folder tree, the config folder and where the branches and tags point. No status walk and no
  /// diff. When the refs moved after all, the full read follows.
  pub(super) fn probe_repository(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // A full read in flight may have started before this change, so the change is folded into its follow-up.
    if self.refresh_gate.is_running() || self.clone_work.as_ref().is_some_and(|work| work.root == root) {
      self.refresh_in_background(cx);
      return;
    }
    let (expanded, folders, started) = (self.expanded.clone(), self.added_folders().to_vec(), self.refresh_started);
    let work = cx.background_executor().spawn({
      let (root, folders, expanded) = (root.clone(), folders.clone(), expanded.clone());
      async move { (explorer::window_rows(&root, &folders, &expanded), ws_git::history_stamp(&root), ws_storage::ProjectConfig::load(&root)) }
    });
    cx.spawn(async move |this, cx| {
      let (rows, stamp, config) = work.await;
      let _ = this.update(cx, |this, cx| {
        // A full read that started meanwhile, or another project, makes this one out of date.
        if this.refresh_started != started || this.projects.active.as_ref() != Some(&root) {
          return;
        }
        if this.project_config != config {
          this.apply_project_config(config, cx);
        }
        if this.expanded == expanded && this.added_folders() == folders && this.rows != rows {
          this.rows = rows;
          cx.notify();
        }
        if this.history_stamp != stamp {
          this.refresh_in_background(cx);
        }
        this.sync_menus(false, cx);
        // The composer and the panel at the right may show another project, which nothing watches: those keep their own pace.
        this.read_composer_branch(cx);
        if this.surface_project(cx).as_ref() != Some(&root) {
          this.reload_side_diff(cx);
        }
        this.load_project_status_if_due(cx);
      });
    })
    .detach();
  }

  /// Colors the diffs of the files that just got changes (or whose change differs), in the background, so opening one finds its colors
  /// ready. Files whose change is the same as before are not touched: their hunks are still in the cache.
  pub(super) fn warm_new_changes(&self, root: &Path, git: Option<&ws_git::Summary>, cx: &mut Context<Self>) {
    const MOST_FILES: usize = 12;
    let Some(git) = git else { return };
    // Looked up by path: asking a list of thousands of changes about each of thousands would stop the interface.
    let known: HashMap<&Path, &ws_git::Change> =
      self.git.iter().flat_map(|git| git.changes.iter()).map(|change| (change.path.as_path(), change)).collect();
    let files: Vec<PathBuf> = git
      .changes
      .iter()
      .filter(|change| known.get(change.path.as_path()) != Some(change))
      .map(|change| change.path.clone())
      .take(MOST_FILES)
      .collect();
    if files.is_empty() {
      return;
    }
    let (root, theme) = (root.to_path_buf(), crate::diff_view::highlight_theme(cx));
    cx.background_executor()
      .spawn(async move {
        for file in files {
          if let Ok(patch) = ws_git::file_diff(&root, &file) {
            crate::diff_view::warm(&theme, &patch);
          }
        }
      })
      .detach();
  }

  /// Reads who committed lately, for the *Add Co-author* menu.
  fn read_recent_authors(&mut self, root: PathBuf, cx: &mut Context<Self>) {
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::recent_authors(&root, RECENT_COMMITS_FOR_AUTHORS, CO_AUTHORS_OFFERED) }
    });
    cx.spawn(async move |this, cx| {
      let authors = work.await;
      let _ = this.update(cx, |this, _| {
        if this.projects.active.as_ref() == Some(&root) {
          this.recent_authors = authors;
        }
      });
    })
    .detach();
  }

  /// Refresh project data while preserving the path that should be shown in the Explorer.
  pub(super) fn refresh_with_explorer_reveal(&mut self, reveal: Option<(PathBuf, ScrollStrategy)>, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      // With no project there is no repository to read, so a launch does not wait for it.
      crate::startup::mark("repository");
      return;
    };
    // Git's checkout is not a stable snapshot for the normal repository and Explorer refresh.
    if self.clone_work.as_ref().is_some_and(|work| work.root == root) {
      return;
    }
    // One read at a time: a request that comes while one runs waits and is served by a single follow-up.
    if self.refresh_gate.request(reveal.clone()) {
      self.start_refresh(root, reveal, cx);
    }
  }

  /// Starts the read the gate allowed. Its end serves whatever waited for it.
  pub(super) fn start_refresh(&mut self, root: PathBuf, reveal: Option<(PathBuf, ScrollStrategy)>, cx: &mut Context<Self>) {
    let expanded = self.expanded.clone();
    let folders = self.added_folders().to_vec();
    self.refresh_started += 1;
    // From here on events tell what this read may have missed: they ask for a follow-up.
    self.full_read = Some((root.clone(), std::time::Instant::now()));
    let epoch = self.refresh_started;
    let work = cx.background_executor().spawn({
      let (root, folders, expanded) = (root.clone(), folders.clone(), expanded.clone());
      async move {
        let states: Vec<_> = folders.iter().map(|folder| super::folders::FolderState::read(folder)).collect();
        // Every two seconds: only a slow or failed round is worth a line in the log.
        let read = ws_activity::timed_quiet(
          "ui",
          if std::env::var_os("WS_PERF_PROJECT").is_some() { 0 } else { REFRESH_NOTABLE_MS },
          || format!("refresh {} (git status + folder tree)", root.display()),
          || {
            (
              ws_git::summary(&root),
              explorer::window_rows(&root, &folders, &expanded),
              ws_git::history_stamp(&root),
              ws_storage::ProjectConfig::load(&root),
            )
          },
          |(git, rows, _, _)| match git {
            Some(git) if git.problem().is_some() => format!("git state unreadable: {}, {} rows", git.problem().unwrap_or_default(), rows.len()),
            Some(_) => format!("ok, {} rows", rows.len()),
            None => format!("failed: not a Git repository, {} rows", rows.len()),
          },
        );
        (read, states)
      }
    });
    cx.spawn(async move |this, cx| {
      let ((git, rows, stamp, config), states) = work.await;
      let _ = this.update(cx, |this, cx| {
        // The first read is back; what follows shows it in this same turn of the interface thread.
        crate::startup::mark("repository");
        // Requests that waited for this read are served now, for whichever project is open by then. This runs before the checks
        // below, which may leave early.
        if let Some(waited) = this.refresh_gate.finish() {
          match this.projects.active.clone() {
            Some(active) => this.start_refresh(active, waited, cx),
            // Nothing is open any more, so nothing is left to read; the gate must not stay busy.
            None => {
              this.refresh_gate.finish();
            }
          }
        }
        // A newer read has already been shown: this one is out of date.
        if epoch < this.refresh_shown {
          return;
        }
        this.refresh_shown = epoch;
        // The read is shown in this same turn of the interface thread, which is when a timed return has its answer.
        if this.returned.is_some_and(|returned| returned.finish(epoch)) {
          this.returned = None;
        }
        // A change of the config folder (a pull brings a new one, someone edits a file) is followed without opening the project again.
        if this.projects.active.as_ref() == Some(&root) && this.project_config != config {
          this.apply_project_config(config, cx);
        }
        if this.settling.is_some_and(|waited| epoch >= waited) {
          this.settling = None;
          cx.notify();
        }
        // A read that failed halfway keeps what the last good read of this project showed, marked as stale by its error, instead of
        // replacing it with an empty list that would look clean.
        let git = if this.projects.active.as_ref() == Some(&root) { git.map(|fresh| fresh.keep_last_known(this.git.as_ref())) } else { git };
        // Explorer expansion affects only the tree. Apply fresh Git status even if a folder changed while the read was running.
        if this.projects.active.as_ref() == Some(&root) && this.git != git {
          this.warm_new_changes(&root, git.as_ref(), cx);
          // Preserve unchecked files that remain changed and forget selections for rows that disappeared.
          if let Some(status) = git.as_ref().filter(|_| !this.excluded.is_empty()) {
            let changed: HashSet<_> = status.changes.iter().map(|change| &change.path).collect();
            this.excluded.retain(|path| changed.contains(path));
          }
          // The picker excludes the checked-out branch and measures every row against it.
          let branch_changed = this.git.as_ref().map(|git| &git.branch) != git.as_ref().map(|git| &git.branch);
          this.set_git_summary(git, cx);
          if branch_changed {
            this.reload_compare_choices(cx);
          }
          this.remember_remote(cx);
          // The views of the extensions follow the repository that is open, shown or not.
          this.sync_contributed(cx);
          cx.notify();
        }
        // The added folders' status colors the tree and the tabs along with the project's.
        let current = this.projects.active.as_ref() == Some(&root) && this.added_folders() == folders;
        if current && this.folder_states != states {
          this.folder_states = states;
          this.set_git_summary(this.git.clone(), cx);
          cx.notify();
        }
        // A tree read only matches the project, its folders and the folder expansion it started with.
        if current && this.expanded == expanded && this.rows != rows {
          this.rows = rows;
          cx.notify();
        }
        if let Some((path, strategy)) = &reveal {
          if this.projects.active.as_ref() == Some(&root)
            && this.sidebar_tab == SidebarTab::Explorer
            && this.selected_entry.as_deref() == Some(path.as_path())
          {
            this.scroll_to_explorer_entry(path, *strategy);
            cx.notify();
          }
        }
        // Refresh the list when branch tips or tag refs change, including a fetch that only brings in tags.
        if this.projects.active.as_ref() == Some(&root) {
          let history_changed = this.history_stamp != stamp;
          this.history_stamp = stamp;
          if history_changed {
            this.read_recent_authors(root.clone(), cx);
            // The branch menu and the cherry-pick list show these without reading the repository when they open.
            this.reload_branches(cx);
          }
          // Retry a failed read even when the refs stay the same.
          if (history_changed || this.history_error.is_some()) && this.sidebar_tab == SidebarTab::Git && this.git_view != GitView::Changes {
            this.refresh_history(cx);
          }
        }
        this.sync_menus(false, cx);
        // A checkout in a terminal changes the branch the composer names.
        this.read_composer_branch(cx);
        this.refresh_line_counts(cx);
        // The navigator shows what is waiting in every project.
        this.load_project_status_if_due(cx);
        if this.all_changes_open
          && this.sidebar_tab == SidebarTab::Git
          && this.git_view == GitView::Changes
          && this.projects.active.as_ref() == Some(&root)
        {
          this.all_changes.update(cx, |view, cx| view.reload(root.clone(), cx));
        }
        // The diff of the panel at the right follows the working tree too.
        this.reload_side_diff(cx);
        // The file shown in the Changes view was edited, saved or committed elsewhere: show what it is now.
        if let Some(file) = this.selected_change.clone() {
          if this.git.as_ref().is_some_and(|git| git.changes.iter().any(|change| change.path == file)) {
            this.change_view.update(cx, |view, cx| view.reload(cx));
          } else {
            this.selected_change = None;
          }
        }
      });
    })
    .detach();
  }
}
