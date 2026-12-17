//! Saving how the open projects' terminals are arranged and building them again. Only the arrangement and the folders come back:
//! every restored pane is a new shell, because the programs that were running are not reattached.

use super::*;
use crate::terminal_layout::{Direction, Node};
use ws_storage::{SavedLayout, SavedNode, TerminalLayouts};

impl Workspace {
  /// Writes the arrangement of every project's terminals, with the folder each shell is in, so the next launch can restore it.
  pub(super) fn save_terminal_layouts(&self, cx: &App) {
    let path = TerminalLayouts::default_path();
    let mut layouts = TerminalLayouts::load(&path);
    for (root, arrangement) in &self.terminal_tabs {
      let fallback = root.clone();
      let tabs = arrangement.tabs.iter().map(|tab| snapshot(tab, &fallback, cx)).collect();
      // The live arrangement keeps to the saved bounds, so a cut here means a state that should not exist; say so in the log.
      let cut = layouts.set(&Self::trust_key(root), SavedLayout { tabs, active: arrangement.active });
      if !cut.is_empty() {
        ws_activity::error("terminal", || {
          format!(
            "The terminal layout of {} exceeded the saved bounds: {} pane(s) merged, {} tab(s) left out.",
            root.display(),
            cut.merged_panes,
            cut.dropped_tabs
          )
        });
      }
    }
    if let Err(error) = layouts.save(&path) {
      ws_activity::error("terminal", || format!("Could not save the terminal layout: {error}"));
    }
  }

  /// Builds the saved arrangement of a project as new shells in the saved folders (the project folder where one is gone). Returns
  /// how many panes were started; nothing is changed when the project has no saved layout or no shell could start.
  pub(super) fn restore_terminals(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) -> usize {
    let layouts = TerminalLayouts::load(&TerminalLayouts::default_path());
    let Some(saved) = layouts.projects.get(&Self::trust_key(root)).cloned() else { return 0 };
    let mut started = 0;
    let mut next_id = 0;
    let mut tabs = Vec::new();
    let mut active = 0;
    for (index, tab) in saved.tabs.iter().enumerate() {
      if let Some(node) = self.rebuild(tab, root, &mut next_id, &mut started, window, cx) {
        if index == saved.active {
          active = tabs.len();
        }
        tabs.push(node);
      }
    }
    if tabs.is_empty() {
      return 0;
    }
    self.terminal_tabs.insert(root.to_path_buf(), Arrangement::from_parts(tabs, active));
    started
  }

  /// One saved node as live terminals; a pane whose shell cannot start drops out and its sibling takes its place.
  fn rebuild(
    &mut self,
    node: &SavedNode,
    root: &Path,
    next_id: &mut u64,
    started: &mut usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<Node<Entity<Terminal>>> {
    match node {
      SavedNode::Pane { directory } => {
        // A folder that is gone, or that left the project's reach, is replaced by the project folder.
        let directory = if directory.is_dir() { directory.clone() } else { root.to_path_buf() };
        let terminal = self.start_terminal(directory, window, cx)?;
        *started += 1;
        Some(Node::Pane(terminal))
      }
      SavedNode::Split { columns, first, second } => {
        let first = self.rebuild(first, root, next_id, started, window, cx);
        let second = self.rebuild(second, root, next_id, started, window, cx);
        match (first, second) {
          (Some(first), Some(second)) => {
            *next_id += 1;
            let direction = if *columns { Direction::Columns } else { Direction::Rows };
            Some(Node::Split { id: *next_id, direction, first: Box::new(first), second: Box::new(second) })
          }
          (only, None) | (None, only) => only,
        }
      }
    }
  }
}

/// A live tab as its saved form.
fn snapshot(node: &Node<Entity<Terminal>>, fallback: &Path, cx: &App) -> SavedNode {
  match node {
    Node::Pane(terminal) => SavedNode::Pane { directory: terminal.read(cx).directory().unwrap_or_else(|| fallback.to_path_buf()) },
    Node::Split { direction, first, second, .. } => SavedNode::Split {
      columns: *direction == Direction::Columns,
      first: Box::new(snapshot(first, fallback, cx)),
      second: Box::new(snapshot(second, fallback, cx)),
    },
  }
}
