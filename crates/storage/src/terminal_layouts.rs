//! How each project's terminals were arranged (`terminal_layouts.json`): tabs, splits and the folder of every pane. Only the
//! arrangement and the folders are kept. The programs that were running are not: a restored pane is a new shell.

use serde_json::{json, Map, Value};
use std::{
  collections::BTreeMap,
  io,
  path::{Path, PathBuf},
};

/// The most tabs kept for a project.
pub const MAX_TABS: usize = 12;

/// The most panes kept for a project, over all its tabs.
pub const MAX_PANES: usize = 24;

/// How deep splits may nest.
pub const MAX_DEPTH: usize = 4;

/// A tab, or the part of one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SavedNode {
  /// One shell and the folder it was in.
  Pane { directory: PathBuf },
  /// Two parts, side by side (`columns`) or one above the other.
  Split { columns: bool, first: Box<SavedNode>, second: Box<SavedNode> },
}

impl SavedNode {
  /// How many panes the node holds.
  pub fn panes(&self) -> usize {
    match self {
      Self::Pane { .. } => 1,
      Self::Split { first, second, .. } => first.panes() + second.panes(),
    }
  }

  fn to_json(&self) -> Value {
    match self {
      Self::Pane { directory } => json!({ "directory": directory.to_string_lossy() }),
      Self::Split { columns, first, second } => json!({ "columns": columns, "first": first.to_json(), "second": second.to_json() }),
    }
  }

  /// Reads a node; one that is too deep or malformed is `None`.
  fn from_json(value: &Value, depth: usize) -> Option<Self> {
    if depth > MAX_DEPTH {
      return None;
    }
    if let Some(directory) = value.get("directory").and_then(Value::as_str) {
      return Some(Self::Pane { directory: PathBuf::from(directory) });
    }
    Some(Self::Split {
      columns: value.get("columns")?.as_bool()?,
      first: Box::new(Self::from_json(value.get("first")?, depth + 1)?),
      second: Box::new(Self::from_json(value.get("second")?, depth + 1)?),
    })
  }
}

/// One project's tabs and the one that was shown.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SavedLayout {
  pub tabs: Vec<SavedNode>,
  pub active: usize,
}

impl SavedLayout {
  /// Cuts the layout to the bounds: the tabs and panes beyond them are dropped, and `active` points at a tab that exists.
  fn bounded(mut self) -> Self {
    let mut panes = 0;
    self.tabs.truncate(MAX_TABS);
    self.tabs.retain(|tab| {
      panes += tab.panes();
      panes <= MAX_PANES
    });
    self.active = self.active.min(self.tabs.len().saturating_sub(1));
    self
  }
}

/// The layouts of every project, by canonical project folder.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TerminalLayouts {
  pub projects: BTreeMap<PathBuf, SavedLayout>,
}

impl TerminalLayouts {
  /// Locate the file shared by every profile of the app.
  pub fn default_path() -> PathBuf {
    crate::data_dir().join("terminal_layouts.json")
  }

  /// Reads the layouts; a missing or damaged file gives none, and a project with nothing usable is left out.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::TERMINAL_LAYOUTS) else { return Self::default() };
    let mut projects = BTreeMap::new();
    for (project, item) in root.get("projects").and_then(Value::as_object).into_iter().flatten() {
      let tabs: Vec<SavedNode> =
        item.get("tabs").and_then(Value::as_array).into_iter().flatten().filter_map(|tab| SavedNode::from_json(tab, 0)).collect();
      let active = item.get("active").and_then(Value::as_u64).unwrap_or(0) as usize;
      let layout = SavedLayout { tabs, active }.bounded();
      if !layout.tabs.is_empty() {
        projects.insert(PathBuf::from(project), layout);
      }
    }
    Self { projects }
  }

  /// Persist the layouts.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let mut projects = Map::new();
    for (project, layout) in &self.projects {
      let tabs: Vec<Value> = layout.tabs.iter().map(SavedNode::to_json).collect();
      projects.insert(project.to_string_lossy().into_owned(), json!({ "active": layout.active, "tabs": tabs }));
    }
    crate::write_document(path, &crate::TERMINAL_LAYOUTS, json!({ "projects": projects }))
  }

  /// Remembers a project's layout; an empty one forgets it.
  pub fn set(&mut self, project: &Path, layout: SavedLayout) {
    let layout = layout.bounded();
    if layout.tabs.is_empty() {
      self.projects.remove(project);
    } else {
      self.projects.insert(project.to_path_buf(), layout);
    }
  }
}
