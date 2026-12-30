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

/// How deep splits may nest: a pane has at most this many splits above it. The live arrangement refuses a split beyond it, so
/// everything that can be shown can also be saved and restored.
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

  /// The folder of the first pane in reading order.
  fn first_directory(&self) -> &Path {
    match self {
      Self::Pane { directory } => directory,
      Self::Split { first, .. } => first.first_directory(),
    }
  }

  /// This node with no pane deeper than [`MAX_DEPTH`] splits. A split that would pass the bound becomes the first pane of its
  /// subtree, so the rest of the tab, with its other panes and folders, is kept. Returns how many panes were merged away.
  fn limited(self, depth: usize) -> (Self, usize) {
    match self {
      Self::Split { .. } if depth >= MAX_DEPTH => {
        let panes = self.panes();
        (Self::Pane { directory: self.first_directory().to_path_buf() }, panes - 1)
      }
      Self::Split { columns, first, second } => {
        let (first, merged_first) = first.limited(depth + 1);
        let (second, merged_second) = second.limited(depth + 1);
        (Self::Split { columns, first: Box::new(first), second: Box::new(second) }, merged_first + merged_second)
      }
      pane => (pane, 0),
    }
  }

  /// Reads a node; a malformed one is `None`. A node nested deeper than [`MAX_DEPTH`] is read in full and cut down by
  /// [`SavedNode::limited`] afterwards, so a deep tab loses its innermost splits and not the whole tab.
  fn from_json(value: &Value, depth: usize) -> Option<Self> {
    // The reader itself needs a bound to stay off the stack limit; far beyond what a window can hold.
    if depth > 4 * MAX_DEPTH {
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

/// What fitting a layout to its bounds changed, so that the caller can say so instead of losing panes silently.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cut {
  /// Panes merged into a neighbor because their splits were nested deeper than [`MAX_DEPTH`].
  pub merged_panes: usize,
  /// Tabs left out because of [`MAX_TABS`] or [`MAX_PANES`].
  pub dropped_tabs: usize,
}

impl Cut {
  /// Whether nothing was changed.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }
}

impl SavedLayout {
  /// Fits the layout to the bounds. Splits nested too deep are merged inside their tab; a tab beyond [`MAX_TABS`], or one that no
  /// longer fits in the pane budget, is dropped while later tabs that do fit are kept. `active` keeps pointing at the same tab, or
  /// at the nearest one that is left.
  fn bounded(mut self) -> (Self, Cut) {
    let mut cut = Cut::default();
    let mut panes = 0;
    let mut kept = Vec::with_capacity(self.tabs.len().min(MAX_TABS));
    // The new position of the tab that was shown: the count of kept tabs before it.
    let mut active = None;
    let mut before_active = 0;
    for (index, tab) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
      let (tab, merged) = tab.limited(0);
      let fits = kept.len() < MAX_TABS && panes + tab.panes() <= MAX_PANES;
      if index == self.active {
        before_active = kept.len();
        active = fits.then_some(kept.len());
      }
      if fits {
        panes += tab.panes();
        cut.merged_panes += merged;
        kept.push(tab);
      } else {
        cut.dropped_tabs += 1;
      }
    }
    if self.active >= kept.len() + cut.dropped_tabs {
      before_active = kept.len();
    }
    self.tabs = kept;
    self.active = active.unwrap_or(before_active).min(self.tabs.len().saturating_sub(1));
    (self, cut)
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
    crate::data_file(&crate::data_dir(), "terminal_layouts.json")
  }

  /// Reads the layouts; a missing or damaged file gives none, and a project with nothing usable is left out.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::TERMINAL_LAYOUTS) else { return Self::default() };
    let mut projects = BTreeMap::new();
    for (project, item) in root.get("projects").and_then(Value::as_object).into_iter().flatten() {
      let tabs: Vec<SavedNode> =
        item.get("tabs").and_then(Value::as_array).into_iter().flatten().filter_map(|tab| SavedNode::from_json(tab, 0)).collect();
      let active = item.get("active").and_then(Value::as_u64).unwrap_or(0) as usize;
      let (layout, _) = SavedLayout { tabs, active }.bounded();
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

  /// Remembers a project's layout; an empty one forgets it. Returns what had to be cut to fit the bounds, which is nothing while the
  /// live arrangement keeps to the same bounds.
  pub fn set(&mut self, project: &Path, layout: SavedLayout) -> Cut {
    let (layout, cut) = layout.bounded();
    if layout.tabs.is_empty() {
      self.projects.remove(project);
    } else {
      self.projects.insert(project.to_path_buf(), layout);
    }
    cut
  }
}
