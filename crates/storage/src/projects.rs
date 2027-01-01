//! Stores a profile's project list, categories, active project, and project editor preferences.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
  fs, io,
  path::{Path, PathBuf},
};

/// Select whether saves preserve the file's existing line endings or use an explicit convention.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEndings {
  #[default]
  Preserve,
  Lf,
  Crlf,
}

impl LineEndings {
  /// Resolve the editor's effective line ending from the setting and original file.
  pub fn crlf(self, original: bool) -> bool {
    match self {
      Self::Preserve => original,
      Self::Lf => false,
      Self::Crlf => true,
    }
  }

  /// Apply the selected line ending policy before writing editor text to disk.
  pub fn encode(self, text: &str) -> std::borrow::Cow<'_, str> {
    if self == Self::Preserve {
      return std::borrow::Cow::Borrowed(text);
    }
    let text = text.replace("\r\n", "\n");
    if self == Self::Crlf {
      text.replace('\n', "\r\n").into()
    } else {
      text.into()
    }
  }
}

/// Stores per-project options used by the editor in the absence of file-level overrides.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ProjectEditorSettings {
  pub tab_size: usize,
  pub hard_tabs: bool,
  pub line_endings: LineEndings,
  pub format_on_save: bool,
}

impl Default for ProjectEditorSettings {
  /// Provide the editor options used for a newly added project.
  fn default() -> Self {
    Self { tab_size: 2, hard_tabs: false, line_endings: LineEndings::Preserve, format_on_save: false }
  }
}

/// A folder the user works in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
  pub path: PathBuf,
  /// The id of the category the project is in; `None` for a project outside any category.
  pub category: Option<String>,
  /// The name shown instead of the folder's name.
  pub name: Option<String>,
  /// The name of the icon shown instead of the first letter.
  pub icon: Option<String>,
  /// The color of the avatar, as `#rrggbb`.
  pub color: Option<String>,
  /// Starred by the user: listed first in the project menu.
  pub favorite: bool,
  /// Added or opened by the user: it stays in the navigator.
  pub listed: bool,
  /// Kept at the top of the navigator.
  pub pinned: bool,
  /// Assistants switched off for this project, by id.
  pub disabled_assistants: Vec<String>,
  /// Branches the user starred in this project: listed first in the branch menu. Kept here, not in the repository.
  pub favorite_branches: Vec<String>,
  /// Branches the user pinned in this project, in the order they were pinned: listed right below the default branch.
  pub pinned_branches: Vec<String>,
  /// Commits the user bookmarked in this project, by full id.
  pub bookmarked_commits: Vec<String>,
  /// Where the repository was cloned from, as it was last seen: what "Clone Again" uses when the folder is gone.
  pub remote_url: Option<String>,
  pub editor: ProjectEditorSettings,
  /// Commands the user saved for this project. Kept here, not in the repository.
  pub actions: Vec<ProjectAction>,
  /// Folders shown in the project's window beside its own, in the order they were added.
  pub folders: Vec<PathBuf>,
}

/// A saved command of a project, run from the card of a conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ProjectAction {
  pub name: String,
  /// The name of its icon; empty is the play mark.
  pub icon: String,
  /// One line or more for the shell, started in the project's folder.
  pub command: String,
  /// Its terminal opens in the panel at the right instead of the drawer under the conversation.
  pub right: bool,
}

impl Project {
  /// Initialize an entry for a directory with the default project settings.
  pub fn new(path: PathBuf) -> Self {
    Self {
      path,
      category: None,
      name: None,
      icon: None,
      color: None,
      favorite: false,
      listed: false,
      pinned: false,
      disabled_assistants: Vec::new(),
      favorite_branches: Vec::new(),
      pinned_branches: Vec::new(),
      bookmarked_commits: Vec::new(),
      remote_url: None,
      editor: ProjectEditorSettings::default(),
      actions: Vec::new(),
      folders: Vec::new(),
    }
  }

  /// The folder's name.
  pub fn folder_name(&self) -> String {
    self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.display().to_string())
  }

  /// The name shown in the interface: the one the user chose, or the folder's.
  pub fn name(&self) -> String {
    self.name.clone().unwrap_or_else(|| self.folder_name())
  }
}

/// A group of projects in the rail, like a folder of servers in Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
  pub id: String,
  /// Empty for a category the user has not named.
  pub name: String,
  /// Shown as one tile instead of its projects.
  pub collapsed: bool,
}

/// The projects in the sidebar and the one that was open last (`projects.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectList {
  pub projects: Vec<Project>,
  pub categories: Vec<Category>,
  /// Whether the project menu folds away the projects that are neither starred nor in a category.
  pub others_collapsed: bool,
  pub active: Option<PathBuf>,
}

impl ProjectList {
  /// Reads the list; a missing or damaged file gives an empty list.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::PROJECTS) else {
      return Self::default();
    };
    let text = |object: &serde_json::Map<String, Value>, key: &str| object.get(key).and_then(Value::as_str).map(str::to_owned);
    let projects: Vec<Project> = root
      .get("projects")
      .and_then(Value::as_array)
      .map(|items| {
        items
          .iter()
          // Plain paths of older files were turned into objects by the schema migration.
          .filter_map(Value::as_object)
          .filter_map(|object| {
            Some(Project {
              path: PathBuf::from(object.get("path")?.as_str()?),
              category: text(object, "category"),
              name: text(object, "name").filter(|name| !name.is_empty()),
              icon: text(object, "icon"),
              color: text(object, "color"),
              favorite: object.get("favorite").and_then(Value::as_bool).unwrap_or(false),
              listed: object.get("listed").and_then(Value::as_bool).unwrap_or(false),
              pinned: object.get("pinned").and_then(Value::as_bool).unwrap_or(false),
              disabled_assistants: object
                .get("disabled_assistants")
                .and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
              favorite_branches: object
                .get("favorite_branches")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
              pinned_branches: object
                .get("pinned_branches")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
              bookmarked_commits: object
                .get("bookmarked_commits")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
              remote_url: text(object, "remote_url").filter(|url| !url.is_empty()),
              editor: object
                .get("editor")
                .cloned()
                .and_then(|value| serde_json::from_value::<ProjectEditorSettings>(value).ok())
                .map(|mut settings| {
                  settings.tab_size = settings.tab_size.clamp(1, 8);
                  settings
                })
                .unwrap_or_default(),
              actions: object.get("actions").cloned().and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default(),
              folders: object
                .get("folders")
                .and_then(Value::as_array)
                .map(|paths| paths.iter().filter_map(|path| path.as_str().map(PathBuf::from)).collect())
                .unwrap_or_default(),
            })
          })
          .collect()
      })
      .unwrap_or_default();
    let mut categories: Vec<Category> = Vec::new();
    for item in root.get("categories").and_then(Value::as_array).into_iter().flatten() {
      let Value::Object(object) = item else { continue };
      let name = text(object, "name").unwrap_or_default();
      let Some(id) = text(object, "id").or_else(|| Some(name.clone()).filter(|name| !name.is_empty())) else { continue };
      if !categories.iter().any(|category| category.id == id) {
        categories.push(Category { id, name, collapsed: object.get("collapsed").and_then(Value::as_bool).unwrap_or(false) });
      }
    }
    let active = root.get("active").and_then(Value::as_str).map(PathBuf::from);
    let others_collapsed = root.get("others_collapsed").and_then(Value::as_bool).unwrap_or(false);
    let mut list = Self { projects, categories, others_collapsed, active };
    // A project never points at a category that does not exist.
    for project in &mut list.projects {
      if project.category.as_ref().is_some_and(|id| !list.categories.iter().any(|category| &category.id == id)) {
        project.category = None;
      }
    }
    list
  }

  /// Persist project entries, categories, and active selection for the profile.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = json!({
      "projects": self.projects.iter().map(|project| json!({
          "path": project.path.to_string_lossy(),
          "category": project.category,
          "name": project.name,
          "icon": project.icon,
          "color": project.color,
          "favorite": project.favorite,
          "listed": project.listed,
          "pinned": project.pinned,
          "disabled_assistants": project.disabled_assistants,
          "favorite_branches": project.favorite_branches,
          "pinned_branches": project.pinned_branches,
          "bookmarked_commits": project.bookmarked_commits,
          "remote_url": project.remote_url,
          "editor": project.editor,
          "actions": project.actions,
          "folders": project.folders.iter().map(|folder| folder.to_string_lossy()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
      "categories": self.categories.iter().map(|category| json!({ "id": category.id, "name": category.name, "collapsed": category.collapsed })).collect::<Vec<_>>(),
      "others_collapsed": self.others_collapsed,
      "active": self.active.as_ref().map(|path| path.to_string_lossy()),
    });
    crate::write_document(path, &crate::PROJECTS, value)
  }

  /// Adds a folder (once) and makes it the active project.
  pub fn add(&mut self, path: PathBuf) {
    if !self.projects.iter().any(|project| project.path == path) {
      self.projects.push(Project::new(path.clone()));
    }
    self.active = Some(path);
    self.list_active();
  }

  /// Keeps the open project in the navigator from now on. Returns whether that changed anything.
  pub fn list_active(&mut self) -> bool {
    let active = self.active.as_deref();
    match self.projects.iter_mut().find(|project| Some(project.path.as_path()) == active && !project.listed) {
      Some(project) => {
        project.listed = true;
        true
      }
      None => false,
    }
  }

  /// Adds folders that are not listed yet, keeping the project that is open. With none open, the first one opens.
  /// Returns how many were added.
  pub fn add_all(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
    let before = self.projects.len();
    for path in paths {
      if !self.projects.iter().any(|project| project.path == path) {
        self.projects.push(Project { listed: true, ..Project::new(path) });
      }
    }
    if self.active.is_none() {
      self.active = self.projects.first().map(|project| project.path.clone());
    }
    self.projects.len() - before
  }

  /// The projects whose folder is gone. A folder that cannot be read for another reason (no permission, a disk that is
  /// not mounted) is not counted: only a folder that is certainly missing.
  pub fn missing_paths(&self) -> Vec<PathBuf> {
    self
      .projects
      .iter()
      .filter(|project| matches!(fs::metadata(&project.path), Err(error) if error.kind() == io::ErrorKind::NotFound))
      .map(|project| project.path.clone())
      .collect()
  }

  /// Shows `folder` in the window of the project at `root`. A folder inside one that is shown, or around it, is refused: a file
  /// would then be listed twice and belong to two roots.
  pub fn add_folder(&mut self, root: &Path, folder: PathBuf) -> Result<(), &'static str> {
    let project = self.projects.iter_mut().find(|project| project.path == root).ok_or("The project is not listed.")?;
    let mut shown = std::iter::once(&project.path).chain(&project.folders);
    if shown.any(|other| folder.starts_with(other) || other.starts_with(&folder)) {
      return Err("That folder overlaps one that is already in the window.");
    }
    project.folders.push(folder);
    Ok(())
  }

  /// Takes a folder out of the window of the project at `root`; it stays on disk.
  pub fn remove_folder(&mut self, root: &Path, folder: &Path) {
    if let Some(project) = self.projects.iter_mut().find(|project| project.path == root) {
      project.folders.retain(|other| other != folder);
    }
  }

  /// The folders shown beside the project at `root`.
  pub fn folders(&self, root: &Path) -> &[PathBuf] {
    self.projects.iter().find(|project| project.path == root).map_or(&[], |project| project.folders.as_slice())
  }

  /// Removes a project from the list; the folder stays on disk.
  pub fn remove(&mut self, path: &Path) {
    self.projects.retain(|project| project.path != path);
    if self.active.as_deref() == Some(path) {
      self.active = self.projects.first().map(|project| project.path.clone());
    }
  }

  /// Points a project at its new folder after the folder was moved, keeping its look, category, favorite and place.
  /// Returns false when `from` is not listed or `to` already is.
  pub fn relocate(&mut self, from: &Path, to: &Path) -> bool {
    if self.projects.iter().any(|project| project.path == to) {
      return false;
    }
    let Some(project) = self.projects.iter_mut().find(|project| project.path == from) else { return false };
    project.path = to.to_path_buf();
    if self.active.as_deref() == Some(from) {
      self.active = Some(to.to_path_buf());
    }
    true
  }

  /// Remembers where a project's repository comes from. Returns whether that changed anything (so the list needs saving).
  pub fn set_remote_url(&mut self, path: &Path, url: &str) -> bool {
    let url = Some(url.trim().to_owned()).filter(|url| !url.is_empty());
    match self.projects.iter_mut().find(|project| project.path == path) {
      Some(project) if project.remote_url != url && url.is_some() => {
        project.remote_url = url;
        true
      }
      _ => false,
    }
  }

  /// Appends a newly starred project to the favorites in display order, or removes its star.
  pub fn set_favorite(&mut self, path: &Path, favorite: bool) {
    let Some(index) = self.projects.iter().position(|project| project.path == path) else { return };
    if self.projects[index].favorite == favorite {
      return;
    }
    self.projects[index].favorite = favorite;
    // Move only the newly starred project, preserving the relative order and categories of the others.
    if favorite {
      let last = self.projects.iter().rposition(|project| project.favorite).unwrap_or(index);
      self.projects[index..=last].rotate_left(1);
    }
  }

  /// Stars or unstars a branch of a project.
  pub fn set_favorite_branch(&mut self, path: &Path, branch: &str, favorite: bool) {
    let Some(project) = self.projects.iter_mut().find(|project| project.path == path) else { return };
    project.favorite_branches.retain(|name| name != branch);
    if favorite {
      project.favorite_branches.push(branch.to_string());
    }
  }

  /// Pins a branch of a project after those pinned before, or unpins it. The star is a separate choice and stays.
  pub fn set_pinned_branch(&mut self, path: &Path, branch: &str, pinned: bool) {
    let Some(project) = self.projects.iter_mut().find(|project| project.path == path) else { return };
    let known = project.pinned_branches.iter().any(|name| name == branch);
    if pinned && !known {
      project.pinned_branches.push(branch.to_string());
    } else if !pinned {
      project.pinned_branches.retain(|name| name != branch);
    }
  }

  /// The pinned branches of a project, in the order they were pinned.
  pub fn pinned_branches(&self, path: &Path) -> &[String] {
    self.projects.iter().find(|project| project.path == path).map_or(&[], |project| project.pinned_branches.as_slice())
  }

  /// Moves the star and the pin of a renamed branch to its new name; the pin keeps its place.
  pub fn rename_branch_marks(&mut self, path: &Path, old: &str, new: &str) {
    let Some(project) = self.projects.iter_mut().find(|project| project.path == path) else { return };
    for names in [&mut project.favorite_branches, &mut project.pinned_branches] {
      let Some(index) = names.iter().position(|name| name == old) else { continue };
      if old != new && names.iter().any(|name| name == new) {
        names.remove(index);
      } else {
        names[index] = new.to_string();
      }
    }
  }

  /// Takes the star and the pin of a deleted branch away, so that a later branch of the same name starts without them.
  pub fn forget_branch_marks(&mut self, path: &Path, branch: &str) {
    self.set_favorite_branch(path, branch, false);
    self.set_pinned_branch(path, branch, false);
  }

  /// Bookmark a commit of a project, or take the bookmark away.
  pub fn set_bookmark(&mut self, path: &Path, commit: &str, bookmarked: bool) {
    let Some(project) = self.projects.iter_mut().find(|project| project.path == path) else { return };
    project.bookmarked_commits.retain(|id| id != commit);
    if bookmarked {
      project.bookmarked_commits.push(commit.to_string());
    }
  }

  /// The bookmarked commits of a project, in the order they were bookmarked.
  pub fn bookmarks(&self, path: &Path) -> &[String] {
    self.projects.iter().find(|project| project.path == path).map_or(&[], |project| project.bookmarked_commits.as_slice())
  }

  /// The starred branches of a project.
  pub fn favorite_branches(&self, path: &Path) -> &[String] {
    self.projects.iter().find(|project| project.path == path).map_or(&[], |project| project.favorite_branches.as_slice())
  }

  /// The starred projects, in list order.
  pub fn favorites(&self) -> impl Iterator<Item = &Project> {
    self.projects.iter().filter(|project| project.favorite)
  }

  /// Adds a category, listed after the others, and returns its id. A category with this name is reused.
  pub fn add_category(&mut self, name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
      return None;
    }
    if let Some(known) = self.categories.iter().find(|category| category.name == name) {
      return Some(known.id.clone());
    }
    let id = (1..).map(|number| format!("category-{number}")).find(|id| self.categories.iter().all(|category| &category.id != id))?;
    self.categories.push(Category { id: id.clone(), name: name.to_owned(), collapsed: false });
    Some(id)
  }

  /// Gives a category a new name; an empty one is ignored.
  pub fn rename_category(&mut self, id: &str, name: &str) {
    let name = name.trim();
    if let Some(category) = self.categories.iter_mut().find(|category| category.id == id).filter(|_| !name.is_empty()) {
      category.name = name.to_owned();
    }
  }

  /// Deletes a category; its projects stay, outside any category.
  pub fn remove_category(&mut self, id: &str) {
    self.categories.retain(|category| category.id != id);
    for project in self.projects.iter_mut().filter(|project| project.category.as_deref() == Some(id)) {
      project.category = None;
    }
  }

  /// Moves a category one place up or down the list.
  pub fn move_category(&mut self, id: &str, up: bool) {
    let Some(at) = self.categories.iter().position(|category| category.id == id) else { return };
    let other = if up { at.checked_sub(1) } else { Some(at + 1).filter(|next| *next < self.categories.len()) };
    if let Some(other) = other {
      self.categories.swap(at, other);
    }
  }

  /// Folds a category's projects away, or shows them again.
  pub fn toggle_category(&mut self, id: &str) {
    if let Some(category) = self.categories.iter_mut().find(|category| category.id == id) {
      category.collapsed = !category.collapsed;
    }
  }

  /// Folds the other projects of the project menu away, or shows them again.
  pub fn toggle_others(&mut self) {
    self.others_collapsed = !self.others_collapsed;
  }

  /// Sets how a project looks in the rail. An empty name, icon or color goes back to the default.
  pub fn set_appearance(&mut self, path: &Path, name: &str, icon: Option<&str>, color: Option<&str>) {
    if let Some(project) = self.projects.iter_mut().find(|project| project.path == path) {
      project.name = Some(name.trim().to_owned()).filter(|name| !name.is_empty() && *name != project.folder_name());
      project.icon = icon.map(str::to_owned);
      project.color = color.map(str::to_owned);
    }
  }
}
