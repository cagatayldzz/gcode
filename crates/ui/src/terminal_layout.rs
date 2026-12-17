//! How the terminals of a project are arranged: tabs, each holding panes that are split side by side or one above the other.
//! Pure data, so that the rules (which pane takes a closed pane's place, which tab opens next) can be tested without a window.

/// How a split lays out its two parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
  /// Side by side.
  Columns,
  /// One above the other.
  Rows,
}

/// A ready-made way to lay out the panes of a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Preset {
  /// Each pane in a tab of its own.
  Single,
  /// Two side by side.
  Columns,
  /// Two, one above the other.
  Rows,
  /// Two columns of two.
  Grid,
}

impl Preset {
  /// How many panes the preset shows together.
  pub fn panes(self) -> usize {
    match self {
      Preset::Single => 1,
      Preset::Columns | Preset::Rows => 2,
      Preset::Grid => 4,
    }
  }
}

/// Which bound stops a tab or a split from being added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Full {
  /// The pane already has the most splits above it.
  Depth,
  /// The project already has the most panes.
  Panes,
  /// The project already has the most tabs.
  Tabs,
}

/// A tab: one pane, or two parts split by a direction, each of which is again a pane or a split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node<T> {
  Pane(T),
  Split {
    /// Names the split, so that its divider keeps its place while the others change.
    id: u64,
    direction: Direction,
    first: Box<Node<T>>,
    second: Box<Node<T>>,
  },
}

impl<T: PartialEq + Clone> Node<T> {
  /// The panes, left to right and top to bottom.
  pub fn panes(&self) -> Vec<&T> {
    match self {
      Node::Pane(pane) => vec![pane],
      Node::Split { first, second, .. } => first.panes().into_iter().chain(second.panes()).collect(),
    }
  }

  /// Find out whether the pane is part of this split subtree.
  pub fn contains(&self, target: &T) -> bool {
    self.panes().into_iter().any(|pane| pane == target)
  }

  /// How many splits are above `target`, or `None` when it is not here.
  pub fn depth_of(&self, target: &T) -> Option<usize> {
    match self {
      Node::Pane(pane) => (pane == target).then_some(0),
      Node::Split { first, second, .. } => first.depth_of(target).or_else(|| second.depth_of(target)).map(|depth| depth + 1),
    }
  }

  /// Splits `target`: it and `new` share its place, `new` after it. `false` when `target` is not here.
  fn split(&mut self, target: &T, new: T, direction: Direction, id: u64) -> bool {
    match self {
      Node::Pane(pane) if pane == target => {
        let old = std::mem::replace(self, Node::Pane(new.clone()));
        *self = Node::Split { id, direction, first: Box::new(old), second: Box::new(Node::Pane(new)) };
        true
      }
      Node::Pane(_) => false,
      Node::Split { first, second, .. } => first.split(target, new.clone(), direction, id) || second.split(target, new, direction, id),
    }
  }

  /// Puts `new` in the place of `target`. `false` when `target` is not here.
  fn replace(&mut self, target: &T, new: T) -> bool {
    match self {
      Node::Pane(pane) if pane == target => {
        *pane = new;
        true
      }
      Node::Pane(_) => false,
      Node::Split { first, second, .. } => first.replace(target, new.clone()) || second.replace(target, new),
    }
  }

  /// Takes `target` out; its sibling takes the place of the split. `None` when it was the only pane.
  fn without(self, target: &T) -> Option<Node<T>> {
    match self {
      Node::Pane(pane) => (pane != *target).then_some(Node::Pane(pane)),
      Node::Split { id, direction, first, second } => match (first.without(target), second.without(target)) {
        (Some(first), Some(second)) => Some(Node::Split { id, direction, first: Box::new(first), second: Box::new(second) }),
        (only, None) | (None, only) => only,
      },
    }
  }
}

/// The tabs of one project and the one that is shown.
#[derive(Clone, Debug)]
pub(crate) struct Arrangement<T> {
  pub tabs: Vec<Node<T>>,
  pub active: usize,
  next_id: u64,
}

impl<T: PartialEq + Clone> Arrangement<T> {
  /// Initialize the terminal tab layout before any panes are added.
  pub fn new() -> Self {
    Self { tabs: Vec::new(), active: 0, next_id: 0 }
  }

  /// An arrangement made of tabs that already exist, as when a saved layout is restored. Split ids continue after the largest.
  pub fn from_parts(tabs: Vec<Node<T>>, active: usize) -> Self {
    fn largest<T>(node: &Node<T>) -> u64 {
      match node {
        Node::Pane(_) => 0,
        Node::Split { id, first, second, .. } => (*id).max(largest(first)).max(largest(second)),
      }
    }
    let next_id = tabs.iter().map(largest).max().unwrap_or(0);
    let active = active.min(tabs.len().saturating_sub(1));
    Self { tabs, active, next_id }
  }

  /// Tell the workspace when the terminal tab collection has no remaining tabs.
  pub fn is_empty(&self) -> bool {
    self.tabs.is_empty()
  }

  /// The tab that is shown.
  pub fn current(&self) -> Option<&Node<T>> {
    self.tabs.get(self.active)
  }

  /// Every pane of every tab.
  pub fn panes(&self) -> Vec<&T> {
    self.tabs.iter().flat_map(Node::panes).collect()
  }

  /// Whether `target` can be split without a pane getting more than `max_depth` splits above it or the project more than `max_panes`
  /// panes. These are the bounds a saved layout is read back with, so a layout that passes can always be restored whole.
  pub fn room_to_split(&self, target: &T, max_depth: usize, max_panes: usize) -> Result<(), Full> {
    let depth = self.tabs.iter().find_map(|tab| tab.depth_of(target)).unwrap_or(0);
    if depth >= max_depth {
      return Err(Full::Depth);
    }
    if self.panes().len() >= max_panes {
      return Err(Full::Panes);
    }
    Ok(())
  }

  /// Whether one more tab with one pane fits within `max_tabs` and `max_panes`.
  pub fn room_for_tab(&self, max_tabs: usize, max_panes: usize) -> Result<(), Full> {
    if self.tabs.len() >= max_tabs {
      return Err(Full::Tabs);
    }
    if self.panes().len() >= max_panes {
      return Err(Full::Panes);
    }
    Ok(())
  }

  /// Opens a tab with one pane and shows it.
  pub fn add_tab(&mut self, pane: T) {
    self.tabs.push(Node::Pane(pane));
    self.active = self.tabs.len() - 1;
  }

  /// Shows another tab.
  pub fn select(&mut self, index: usize) {
    if index < self.tabs.len() {
      self.active = index;
    }
  }

  /// Splits `target` in two with `new` after it, and shows its tab. `false` when `target` is in no tab.
  pub fn split(&mut self, target: &T, new: T, direction: Direction) -> bool {
    let Some(index) = self.tabs.iter().position(|tab| tab.contains(target)) else { return false };
    self.next_id += 1;
    let id = self.next_id;
    self.active = index;
    self.tabs[index].split(target, new, direction, id)
  }

  /// Lays the shown tab's panes out as the preset says, filling empty places with `fresh`. No pane is dropped: those beyond the
  /// preset's places get tabs of their own after it.
  pub fn arrange(&mut self, preset: Preset, fresh: Vec<T>) {
    let index = self.active.min(self.tabs.len());
    let mut panes: Vec<T> = self.current().map(|tab| tab.panes().into_iter().cloned().collect()).unwrap_or_default();
    panes.extend(fresh);
    if panes.is_empty() {
      return;
    }
    if index < self.tabs.len() {
      self.tabs.remove(index);
    }
    let rest = panes.split_off(preset.panes().min(panes.len()));
    let mut split = |direction, first, second| {
      self.next_id += 1;
      Node::Split { id: self.next_id, direction, first: Box::new(first), second: Box::new(second) }
    };
    let mut shown = panes.into_iter().map(Node::Pane);
    let Some(first) = shown.next() else { return };
    let tab = match (shown.next(), shown.next(), shown.next()) {
      (None, ..) => first,
      (Some(second), None, _) => split(if preset == Preset::Rows { Direction::Rows } else { Direction::Columns }, first, second),
      (Some(second), Some(third), fourth) => {
        // A grid reads left to right, then top to bottom: the first and third pane share the left column.
        let left = split(Direction::Rows, first, third);
        let right = match fourth {
          Some(fourth) => split(Direction::Rows, second, fourth),
          None => second,
        };
        split(Direction::Columns, left, right)
      }
    };
    self.tabs.insert(index, tab);
    for (offset, pane) in rest.into_iter().enumerate() {
      self.tabs.insert(index + 1 + offset, Node::Pane(pane));
    }
    self.active = index;
  }

  /// Puts `new` in the place of `target`, in the same tab and split, and shows that tab. `false` when `target` is in no tab.
  pub fn replace(&mut self, target: &T, new: T) -> bool {
    let Some(index) = self.tabs.iter().position(|tab| tab.contains(target)) else { return false };
    self.active = index;
    self.tabs[index].replace(target, new)
  }

  /// Takes a pane out. A tab left without panes goes too, and the tab on its right (else on its left) is shown.
  pub fn remove(&mut self, target: &T) {
    let Some(index) = self.tabs.iter().position(|tab| tab.contains(target)) else { return };
    let tab = self.tabs.remove(index);
    match tab.without(target) {
      Some(rest) => self.tabs.insert(index, rest),
      None => {
        if self.active > index || self.active >= self.tabs.len() {
          self.active = self.active.saturating_sub(1);
        }
        return;
      }
    }
    self.active = self.active.min(self.tabs.len() - 1);
  }
}
