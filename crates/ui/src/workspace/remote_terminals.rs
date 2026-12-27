//! The terminals a window holds, for the paired phone to look at.

use super::*;

// What a window holds, for the phone.
impl Workspace {
  /// The terminals of a folder: its tabs and the shells beside its conversations.
  pub(crate) fn remote_terminals(&self, root: &Path) -> Vec<Entity<Terminal>> {
    let tabbed = self.terminal_tabs.get(root).into_iter().flat_map(|tabs| tabs.panes());
    let side = self.side_shells.iter().filter(|shell| shell.root == root).map(|shell| &shell.terminal);
    tabbed.chain(side).cloned().collect()
  }
}
