//! Counts what a window still owns, so that a test can tell whether closing a project released it.

use super::*;
use gpui_kit::base::Root;

/// What a window owns right now. Caches with a limit of their own (highlighting, diffs) are not listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceCensus {
  /// Terminal panes, in the drawer and in the panels at the right.
  pub terminals: usize,
  /// The subscriptions that follow those panes.
  pub terminal_subscriptions: usize,
  /// File buffers held by the editor groups.
  pub editor_buffers: usize,
  /// Projects that are not shown whose tabs the editor groups remember.
  pub editor_projects: usize,
  /// Projects that are not shown whose view the window remembers.
  pub retained_views: usize,
}

/// The census of the window behind `handle`; `None` when it is not a workspace window.
pub fn resource_census(handle: AnyWindowHandle, cx: &mut App) -> Option<ResourceCensus> {
  let root = handle.downcast::<Root>()?;
  let workspace = root.read(cx).ok()?.view().clone().downcast::<Workspace>().ok()?;
  Some(workspace.read(cx).census(cx))
}

impl Workspace {
  /// Count what this window holds.
  fn census(&self, cx: &App) -> ResourceCensus {
    let mut census = ResourceCensus {
      terminals: self.terminal_tabs.values().map(|tabs| tabs.panes().len()).sum::<usize>() + self.side_shells.len(),
      terminal_subscriptions: self.terminal_subscriptions.values().map(Vec::len).sum(),
      retained_views: self.retained.len(),
      ..ResourceCensus::default()
    };
    for panel in self.editor_panels() {
      let (buffers, projects) = panel.read(cx).held();
      census.editor_buffers += buffers;
      census.editor_projects += projects;
    }
    census
  }
}
