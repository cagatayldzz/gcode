//! The terminals a window holds, for the paired phone: listing them, opening new ones and closing them. Nothing here moves the
//! keyboard or changes what the computer shows; a new terminal waits in a tab behind the one in use.

use super::*;
use crate::strings::tr;
use ws_remote::ShellKind;

/// A terminal with the tab and pane that show it.
type Placed = (Entity<Terminal>, Option<(usize, usize)>);

// What a window holds, for the phone.
impl Workspace {
  /// The terminals of a folder: its tabs and the shells beside its conversations.
  pub(crate) fn remote_terminals(&self, root: &Path) -> Vec<Entity<Terminal>> {
    let tabbed = self.terminal_tabs.get(root).into_iter().flat_map(|tabs| tabs.panes());
    let side = self.side_shells.iter().filter(|shell| shell.root == root).map(|shell| &shell.terminal);
    tabbed.chain(side).cloned().collect()
  }

  /// Each terminal of a folder with the tab and pane that show it; one beside a conversation has no tab.
  pub(crate) fn remote_places(&self, root: &Path) -> Vec<Placed> {
    let tabbed = self.terminal_tabs.get(root).into_iter().flat_map(|tabs| {
      tabs
        .tabs
        .iter()
        .enumerate()
        .flat_map(|(tab, node)| node.panes().into_iter().enumerate().map(move |(pane, terminal)| (terminal.clone(), Some((tab, pane)))))
    });
    let side = self.side_shells.iter().filter(|shell| shell.root == root).map(|shell| (shell.terminal.clone(), None));
    tabbed.chain(side).collect()
  }

  /// Brings back the terminals the session host kept for a folder, so that the phone finds them instead of starting others.
  pub(crate) fn remote_adopt(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    self.adopt_kept_terminals(root, window, cx);
  }

  /// Starts what a phone asked for in `root` and returns its terminal. Trust, limits and credential grants are those of the
  /// same action on the computer, but nothing asks a question here: what would need one is refused.
  pub(crate) fn remote_open_terminal(
    &mut self,
    root: PathBuf,
    what: &ShellKind,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<EntityId, String> {
    if !root.is_dir() {
      return Err(tr("remoteNoProject").to_string());
    }
    let failed = || tr("remoteTerminalFailed").to_string();
    let launch = Launch { project: root.clone(), kind: ProcessKind::Shell };
    let terminal = match what {
      ShellKind::Task { task } => return self.remote_run_task(root, task, window, cx),
      ShellKind::Shell { split: Some(split), down } => {
        let target = self.terminal_tabs.get(&root).and_then(|tabs| tabs.panes().into_iter().find(|pane| shell_id(pane) == *split).cloned());
        let target = target.ok_or_else(|| tr("remoteNoTerminal").to_string())?;
        let tabs = self.terminal_tabs.get(&root).ok_or_else(failed)?;
        tabs.room_to_split(&target, ws_storage::MAX_LAYOUT_DEPTH, ws_storage::MAX_PANES).map_err(Self::full_message)?;
        let terminal = self.start_program_for(root.clone(), root.clone(), None, launch, tr("terminalsAShell"), window, cx).ok_or_else(failed)?;
        let direction = if *down { Direction::Rows } else { Direction::Columns };
        let tabs = self.terminal_tabs.entry(root).or_insert_with(Arrangement::new);
        if !tabs.split(&target, terminal.clone(), direction) {
          tabs.add_tab_behind(terminal.clone());
        }
        terminal
      }
      ShellKind::Shell { split: None, .. } => {
        self.tab_room(&root)?;
        let terminal = self.start_program_for(root.clone(), root.clone(), None, launch, tr("terminalsAShell"), window, cx).ok_or_else(failed)?;
        self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab_behind(terminal.clone());
        terminal
      }
      ShellKind::Ssh { profile } => {
        self.tab_room(&root)?;
        let saved = ws_storage::SshProfiles::load(&ws_storage::SshProfiles::default_path());
        let command = saved.profiles.iter().find(|saved| saved.name == *profile).ok_or_else(|| tr("remoteNoConnection").to_string())?.command()?;
        let terminal = self.start_ssh(root.clone(), command, window, cx).ok_or_else(failed)?;
        self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab_behind(terminal.clone());
        terminal
      }
    };
    cx.notify();
    Ok(terminal.entity_id())
  }
}

/// The name a terminal goes by for the phone; it lasts as long as the app runs.
pub(crate) fn shell_id(terminal: &Entity<Terminal>) -> String {
  terminal.entity_id().as_u64().to_string()
}
