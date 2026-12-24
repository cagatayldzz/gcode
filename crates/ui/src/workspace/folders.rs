//! Folders shown in a window beside the project's own. The project stays what the window is about (its terminals, conversations,
//! settings and Git tab); the added folders join the Explorer, Go to File and the project search, and the Explorer says where each
//! one's repository stands. They are kept per project in the project list.

use super::*;
use crate::strings::{tr, trf};

/// What adds a folder, in the Explorer's menus.
pub(super) const ADD_FOLDER_LABEL: &str = "Add Folder to Window…";

/// Where one added folder stands, as last read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FolderState {
  folder: PathBuf,
  /// The branch and the number of changes; `None` outside a repository.
  status: Option<SharedString>,
  /// The changed files of the folder, by the path the Explorer lists them under.
  pub(super) files: Vec<(PathBuf, ws_git::ChangeKind)>,
}

impl FolderState {
  /// Reads the folder's repository. This reads the disk, so it belongs on a background thread.
  pub(super) fn read(folder: &Path) -> Self {
    let mut state = Self { folder: folder.to_path_buf(), status: None, files: Vec::new() };
    if !folder.is_dir() {
      state.status = Some("not found".into());
      return state;
    }
    let Some((summary, workdir)) = ws_git::summary(folder).zip(ws_git::workdir_file(folder, Path::new(""))) else { return state };
    // Git may name the folder through resolved symlinks: keep the spelling the Explorer lists it under.
    let resolved = folder.canonicalize().ok();
    state.files = summary
      .changes
      .iter()
      .filter_map(|change| {
        let path = workdir.join(&change.path);
        let path = if path.starts_with(folder) { path } else { folder.join(path.strip_prefix(resolved.as_ref()?).ok()?) };
        Some((path, change.kind))
      })
      .collect();
    state.status = Some(describe(&summary.branch, summary.is_known().then_some(state.files.len())).into());
    state
  }
}

/// The words beside a folder's heading: the branch, then how much changed (`None` when that could not be read).
fn describe(branch: &str, changed: Option<usize>) -> String {
  match changed {
    None => trf("{branch} · status unreadable", &[&branch]),
    Some(0) => branch.to_owned(),
    Some(count) => trf("{branch} · {count} changed", &[&branch, &count]),
  }
}

impl Workspace {
  /// The folders added to the open project's window.
  pub(super) fn added_folders(&self) -> &[PathBuf] {
    self.projects.active.as_deref().map_or(&[], |root| self.projects.folders(root))
  }

  /// The project's folder, then the added ones; empty without an open project.
  pub(super) fn window_roots(&self) -> Vec<PathBuf> {
    self.projects.active.iter().chain(self.added_folders()).cloned().collect()
  }

  /// The folder of the window that `path` is in.
  pub(super) fn root_of(&self, path: &Path) -> Option<PathBuf> {
    self.window_roots().into_iter().find(|root| path.starts_with(root))
  }

  /// How a file is named in lists: below its folder, under the folder's name when the window has several.
  pub(super) fn shown_path(&self, path: &Path) -> PathBuf {
    let roots = self.window_roots();
    let Some((at, relative)) = roots.iter().enumerate().find_map(|(at, root)| Some((at, path.strip_prefix(root).ok()?))) else {
      return path.to_path_buf();
    };
    if roots.len() == 1 {
      return relative.to_path_buf();
    }
    let labels = explorer::root_labels(&roots.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    Path::new(&labels[at]).join(relative)
  }

  /// Where the repository of the folder headed by `root` stands.
  pub(super) fn folder_status(&self, root: &Path) -> Option<SharedString> {
    if self.projects.active.as_deref() == Some(root) {
      let git = self.git.as_ref()?;
      return Some(describe(&git.branch, git.is_known().then_some(git.changed())).into());
    }
    self.folder_states.iter().find(|state| state.folder == root)?.status.clone()
  }

  /// Asks for folders and shows them beside the open project.
  pub(super) fn add_folder_to_window(&mut self, _: &crate::AddFolderToWindow, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info(tr("Open a project to add a folder to its window.")), cx);
      return;
    };
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some(tr("Add").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(folders))) = picked.await else { return };
      let _ = this.update_in(cx, |this, window, cx| {
        let mut added = false;
        for folder in folders {
          match this.projects.add_folder(&root, folder) {
            Ok(()) => added = true,
            Err(message) => window.push_notification(crate::failure(message), cx),
          }
        }
        if added {
          this.folders_changed(cx);
          if this.projects.active.as_ref() == Some(&root) {
            this.sidebar_visible = true;
            this.sidebar_tab = SidebarTab::Explorer;
          }
        }
      });
    })
    .detach();
  }

  /// Takes a folder out of the window; it stays on disk and its open tabs stay open.
  pub(super) fn remove_folder(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.projects.remove_folder(&root, folder);
    self.folder_states.retain(|state| state.folder != folder);
    self.expanded.retain(|path| !path.starts_with(folder));
    if self.selected_entry.as_ref().is_some_and(|path| path.starts_with(folder)) {
      self.selected_entry = None;
    }
    self.explorer_selection.retain(|path| !path.starts_with(folder));
    // A search in progress or shown still lists the folder's files.
    self.close_project_search(cx);
    self.ensure_project_search(window, cx);
    self.folders_changed(cx);
  }

  /// Makes an added folder the window's project, with its own Git tab, terminals and conversations.
  pub(super) fn open_folder_as_project(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.switch_project(window, cx, move |projects| projects.add(folder));
  }

  /// Saves the list and shows the tree, the status and the watching that fit the folders there are now.
  fn folders_changed(&mut self, cx: &mut Context<Self>) {
    self.persist_projects(cx);
    self.set_git_summary(self.git.clone(), cx);
    self.warm_index(cx);
    self.refresh_after_change(cx);
    cx.notify();
  }
}
