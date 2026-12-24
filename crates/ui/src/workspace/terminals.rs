//! Terminal tabs and pane layout.

use super::*;
use crate::strings::{tr, trf};
use crate::terminal::SshNotice;
use crate::terminal_layout::{Full, Preset};
use crate::{CopySelection, GoToFile, OpenCommandPalette, PasteClipboard, SaveFile, SearchProject, ShowShortcuts};

/// Which project a process starts for and what kind of process it is: together they decide which credentials it may receive.
#[derive(Clone, Debug)]
pub(crate) struct Launch {
  /// The project folder (not the worktree or folder the process runs in).
  pub project: PathBuf,
  pub kind: ProcessKind,
}

/// The program to run, `None` for the login shell, and the variables it starts with.
pub(super) type LaunchParts = (Option<(String, Vec<String>)>, Vec<(String, String)>);

impl Workspace {
  /// The folder trust and grants are recorded under: the canonical path, so a link or a changed spelling never reads as another project.
  pub(crate) fn trust_key(root: &Path) -> PathBuf {
    crate::trust_gate::key(root)
  }

  /// Whether the user trusts the project at `root` to run its own tasks, scripts and agent instructions.
  pub(crate) fn project_trusted(&self, root: &Path, cx: &App) -> bool {
    crate::trust_gate::trusted(&self.settings.read(cx).trust, root)
  }

  /// The credentials a process may receive: only the secrets granted for this project and kind, and none in an untrusted project.
  /// Nothing is read from the Keychain when nothing can be granted.
  fn credential_environment(&self, launch: &Launch, cx: &App) -> Vec<(String, String)> {
    // The grants are read from the file at every start: a grant or a revocation made outside the app (the file is plain text) applies
    // to the next process without restarting the app.
    let trust = self.settings.read(cx).trust_from_disk();
    ws_hosting::granted_secret_environment(&ws_storage::data_dir().join("secrets.json"), &trust, &Self::trust_key(&launch.project), launch.kind)
      .into_iter()
      .map(|entry| (entry.name, entry.value))
      .collect()
  }

  /// The folder whose terminals are in use: the home folder for the computer's own terminal, else the open project.
  pub(super) fn terminal_root(&self) -> Option<PathBuf> {
    if self.system_terminal {
      std::env::home_dir()
    } else {
      self.projects.active.clone()
    }
  }

  /// Terminals are on screen: the computer's own, or the project's.
  pub(super) fn terminal_visible(&self) -> bool {
    self.system_terminal || self.terminal_open
  }

  /// Where the terminals on screen are: the computer's own always fill the window.
  pub(super) fn shown_terminal_place(&self) -> TerminalPlace {
    // A terminal chosen from the plus button fills the area under the row, unless two editors are shown: then it takes the second one's place.
    if self.system_terminal || (self.terminal_pane_tab && !self.terminal_in_split()) {
      TerminalPlace::Full
    } else {
      self.terminal_place
    }
  }

  /// Whether the terminals are in the place of the second editor: they were chosen from the plus button while two editors are shown.
  pub(super) fn terminal_in_split(&self) -> bool {
    self.terminal_pane_tab && !self.system_terminal && self.split_open && self.split_editor.is_some()
  }

  /// The tabs of the shells in use.
  pub(super) fn arrangement(&self) -> Option<&Arrangement<Entity<Terminal>>> {
    self.terminal_root().and_then(|root| self.terminal_tabs.get(&root))
  }

  /// Check whether a terminal in the project has foreground work.
  pub(super) fn project_has_terminal_activity(&self, root: &Path, cx: &App) -> bool {
    let drawer = self.terminal_tabs.get(root).into_iter().flat_map(|tabs| tabs.panes());
    let side = self.side_shells.iter().filter(|(project, _)| project == root).map(|(_, terminal)| terminal);
    drawer.chain(side).any(|terminal| terminal.read(cx).has_foreground_job())
  }

  /// Starts a shell if terminals are on screen and have none. Opening a project starts none otherwise: the drawer under a
  /// conversation offers what to open instead.
  pub(super) fn ensure_shown_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Terminals kept from the last run come back with their project, shown or not, so their work is visible in the window.
    if let Some(root) = self.projects.active.clone() {
      self.adopt_kept_terminals(&root, window, cx);
    }
    if self.terminal_visible() {
      self.ensure_terminal(window, cx);
    }
  }

  /// Starts a shell in the open project if it has none.
  pub(super) fn ensure_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // A shell cannot start in a folder that is gone; the project's page says so instead.
    if !root.is_dir() {
      return;
    }
    self.adopt_kept_terminals(&root, window, cx);
    if self.terminal_tabs.get(&root).is_none_or(Arrangement::is_empty) {
      if let Some(terminal) = self.start_terminal(root.clone(), window, cx) {
        self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal);
      }
    }
  }

  /// Shows the terminals the session host kept for `root`, each in a tab, once per window. Nothing is started again: a shell
  /// that ended while the app was closed is forgotten, and one another window shows stays there.
  fn adopt_kept_terminals(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    #[cfg(unix)]
    {
      let Some(host) = crate::session_host::host_to_adopt_from() else { return };
      if !self.adopted_terminals.insert(root.to_path_buf()) {
        return;
      }
      for kept in host.kept().into_iter().filter(|kept| kept.owner == root && !kept.in_use) {
        if kept.ended {
          host.discard(kept.id);
          continue;
        }
        // What does not fit stays in the host and comes back at the next start.
        if self.tab_room(root).is_err() {
          break;
        }
        let launch = Launch { project: root.to_path_buf(), kind: ProcessKind::Shell };
        // The variables are not given to the running shell; they name what an export of its output must leave out.
        let (_, environment) = self.launch_parts(None, &launch, cx);
        let scrollback = self.settings.read(cx).preferences.terminal_scrollback as usize;
        let owner = crate::session_host::Owner::Kept { host: host.clone(), id: kept.id };
        match Terminal::start(root.to_path_buf(), None, environment, scrollback, None, owner, cx) {
          Ok(started) => {
            let terminal = self.wire_terminal(started, root.to_path_buf(), window, cx);
            terminal.read(cx).refresh_directory();
            self.terminal_tabs.entry(root.to_path_buf()).or_insert_with(Arrangement::new).add_tab(terminal);
          }
          Err(error) => window.push_notification(crate::failure(trf("Could not reattach a terminal: {error}", &[&error])), cx),
        }
      }
    }
    #[cfg(not(unix))]
    {
      let _ = (root, window, cx);
    }
  }

  /// Called while the app quits: running commands stay with the session host, idle shells end as they always did.
  pub(super) fn release_terminals(&mut self, cx: &mut Context<Self>) {
    #[cfg(unix)]
    {
      ws_terminal::keep_hosted_sessions();
      let tabbed = self.terminal_tabs.values().flat_map(|tabs| tabs.panes());
      tabbed.chain(self.side_shells.iter().map(|(_, terminal)| terminal)).for_each(|terminal| terminal.read(cx).end_if_idle());
      if let Some(host) = crate::session_host::host() {
        host.shut_down_if_unused();
      }
    }
    #[cfg(not(unix))]
    {
      let _ = cx;
    }
  }

  /// Starts a shell in `root`; the caller puts it in a tab or a pane.
  pub(super) fn start_terminal(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
    let launch = Launch { project: root.clone(), kind: ProcessKind::Shell };
    self.start_program(root, None, launch, tr("a shell"), window, cx)
  }

  /// The program and variables a process of this project and kind starts with.
  pub(super) fn launch_parts(&self, program: Option<(String, Vec<String>)>, launch: &Launch, cx: &App) -> LaunchParts {
    let mut environment = self.credential_environment(launch, cx);
    // The project's active environment profile adds plain variables; a secret never comes from here (see `set_environment_variable`).
    let profile = ws_storage::Environments::load(&ws_storage::Environments::default_path()).active_variables(&Self::trust_key(&launch.project));
    // A granted secret of the same name wins over a plain variable.
    let granted: Vec<String> = environment.iter().map(|(name, _)| name.clone()).collect();
    environment.extend(profile.into_iter().filter(|(name, _)| !granted.contains(name)));
    // An agent session starts without the credentials that sit in the app's own environment (cloud tokens, keys, the SSH agent), except
    // the ones the user listed (`agent_environment`) and the secrets granted to agents. Shells and scripts keep what the user's own tools need.
    let program = match (launch.kind, program) {
      (ProcessKind::Agent, Some(program)) => {
        let inherited = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
        let granted: Vec<String> = environment.iter().map(|(name, _)| name.clone()).collect();
        Some(ws_terminal::without_credentials(program, inherited, &self.settings.read(cx).preferences.agent_environment, &granted))
      }
      (_, program) => program,
    };
    // What the user runs in a terminal signs in as the account in use. A conversation stays on its own account instead.
    if launch.kind != ProcessKind::Agent {
      let chosen = crate::agent_settings::chosen_accounts(&self.settings.read(cx).preferences.agents);
      let file = crate::agent_settings::accounts_file();
      let taken: Vec<String> = environment.iter().map(|(name, _)| name.clone()).collect();
      let root = ws_storage::data_dir().join("agent-accounts");
      environment.extend(crate::terminal_accounts::environment(&file, &root, &chosen, &taken));
    }
    (program, environment)
  }

  /// Starts `program` in `root` (the login shell for `None`); `launch` says which project and kind of process the credentials are
  /// granted for, and `what` names the program in the notification when it cannot start.
  pub(crate) fn start_program(
    &mut self,
    root: PathBuf,
    program: Option<(String, Vec<String>)>,
    launch: Launch,
    what: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<Entity<Terminal>> {
    let (program, environment) = self.launch_parts(program, &launch, cx);
    // The shell reads this file before each command, so it has to be current when the shell starts.
    let chosen = crate::agent_settings::chosen_accounts(&self.settings.read(cx).preferences.agents);
    if let Err(error) = crate::terminal_accounts::write(&crate::agent_settings::accounts_file(), &chosen) {
      window.push_notification(crate::failure(trf("Could not pass the account in use to the terminals: {error}", &[&error])), cx);
    }
    let preferences = &self.settings.read(cx).preferences;
    let scrollback = preferences.terminal_scrollback as usize;
    // Command marks are for shells the user types in; scripts and agents run as they are.
    let integration = (preferences.shell_integration && launch.kind == ProcessKind::Shell && program.is_none())
      .then(|| ws_storage::data_dir().join("shell-integration"))
      .filter(|folder| ws_terminal::install_shell_integration(folder).is_ok());
    // Only the shells a person works in are handed to the host: scripts, SSH connections and assistants are followed by the
    // window that started them and end with it.
    let owner = match crate::session_host::host_for_new_shells()
      .filter(|_| launch.kind == ProcessKind::Shell && program.is_none() && preferences.persistent_terminals)
    {
      Some(host) => crate::session_host::Owner::Host { host, project: self.terminal_root().unwrap_or_else(|| launch.project.clone()) },
      None => crate::session_host::Owner::App,
    };
    let started = match Terminal::start(root.clone(), program, environment, scrollback, integration, owner, cx) {
      Ok(started) => started,
      Err(error) => {
        window.push_notification(crate::failure(trf("Could not start {what}: {error}", &[&what, &error])), cx);
        return None;
      }
    };
    if let Some(error) = started.not_kept() {
      let message = trf("This terminal ends when the app is closed, because the session host could not take it: {error}", &[&error]);
      window.push_notification(Notification::warning(message), cx);
    }
    Some(self.wire_terminal(started, root, window, cx))
  }

  /// Makes the view of a started shell and follows what it reports.
  fn wire_terminal(&mut self, started: crate::terminal::Started, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Entity<Terminal> {
    let terminal = cx.new(|cx| Terminal::new(started, cx));
    self._terminal_subscriptions.push(cx.subscribe_in(&terminal, window, |this, terminal, notice: &SshNotice, window, cx| match notice {
      SshNotice::Reconnect => this.restart_pane(terminal.clone(), window, cx),
      SshNotice::Close => this.close_pane(terminal.clone(), window, cx),
    }));
    self._terminal_subscriptions.push(cx.subscribe_in(&terminal, window, |this, terminal, exited: &TerminalExited, window, cx| {
      // A failed SSH connection keeps its pane, so the reason stays readable.
      if terminal.update(cx, |terminal, cx| terminal.keep_after_exit(exited.0, cx)) {
        return;
      }
      if !this.script_exited(terminal, exited.0, window, cx) {
        this.close_pane(terminal.clone(), window, cx);
      }
    }));
    // A bell rung in the pane the user is in asks for nothing.
    self._terminal_subscriptions.push(cx.subscribe_in(&terminal, window, |this, terminal, _: &TerminalActivityChanged, window, cx| {
      if this.watches(terminal, window, cx) && terminal.read(cx).needs_attention() {
        terminal.update(cx, |terminal, cx| terminal.mark_seen(cx));
      }
      cx.notify();
    }));
    let focus = terminal.read(cx).focus_handle(cx);
    let seen = terminal.downgrade();
    self._terminal_subscriptions.push(cx.on_focus(&focus, window, move |_, _, cx| {
      let _ = seen.update(cx, |terminal, cx| terminal.mark_seen(cx));
    }));
    // A long command that ends while the user is looking at something else is announced; one in the focused terminal is not.
    let project = root.clone();
    self._terminal_subscriptions.push(cx.subscribe_in(&terminal, window, move |this, terminal, finished: &TerminalJobFinished, window, cx| {
      let watching = this.watches(terminal, window, cx);
      if !watching {
        terminal.update(cx, |terminal, cx| terminal.mark_done(cx));
      }
      // The user can turn the announcement off in Settings; the preference is read at the moment a command ends.
      if !this.settings.read(cx).preferences.command_finished_notice {
        return;
      }
      let place = project.file_name().map_or_else(|| project.display().to_string(), |name| name.to_string_lossy().into_owned());
      if let Some(message) = crate::job_report::finished_message(&place, finished.0).filter(|_| !watching) {
        window.push_notification(Notification::info(message), cx);
      }
    }));
    terminal
  }

  /// Whether the user is looking at this pane.
  fn watches(&self, terminal: &Entity<Terminal>, window: &Window, cx: &App) -> bool {
    self.window_active
      && !self.automations_open
      && self.composer.is_none()
      && self.shown_chat.is_none()
      && terminal.read(cx).focus_handle(cx).contains_focused(window, cx)
  }

  /// Sends Control+C to the command running in the focused terminal. It is the polite way to stop: the program can clean up, and
  /// nothing is killed behind its back. A terminal with no command running is left alone.
  pub(super) fn stop_terminal_command(&mut self, _: &crate::StopTerminalCommand, window: &mut Window, cx: &mut Context<Self>) {
    match self.focused_terminal(window, cx).filter(|terminal| terminal.read(cx).has_foreground_job()) {
      Some(terminal) => terminal.read(cx).interrupt(),
      None => window.push_notification(Notification::info(tr("No command is running in this terminal.")), cx),
    }
  }

  /// What the terminals of this window are running, as `project: program`, for a question before the app ends.
  pub(crate) fn unfinished_work(&self, cx: &App) -> Vec<String> {
    let tabbed = self.terminal_tabs.iter().flat_map(|(root, tabs)| tabs.panes().into_iter().map(move |terminal| (root, terminal)));
    let side = self.side_shells.iter().map(|(root, terminal)| (root, terminal));
    let mut seen = std::collections::HashSet::new();
    tabbed
      .chain(side)
      .filter(|(_, terminal)| seen.insert(terminal.entity_id()))
      .filter_map(|(root, terminal)| {
        let work = terminal.read(cx).unfinished_work()?;
        let project = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Some(trf("{project}: {work}", &[&project, &work]))
      })
      .collect()
  }

  /// Lists every terminal with foreground work, in every project. **Stop** sends Ctrl+C like the keys do; **Force quit** ends the whole
  /// shell and what it started, for a program that ignores Ctrl+C. Nothing is stopped without a click.
  pub(super) fn show_running_commands(&mut self, _: &crate::ShowRunningCommands, window: &mut Window, cx: &mut Context<Self>) {
    let running: Vec<(PathBuf, Entity<Terminal>)> = self
      .terminal_tabs
      .iter()
      .flat_map(|(root, tabs)| tabs.panes().into_iter().map(move |terminal| (root.clone(), terminal.clone())))
      .chain(self.side_shells.iter().cloned())
      .filter(|(_, terminal)| terminal.read(cx).has_foreground_job())
      .collect();
    if running.is_empty() {
      window.push_notification(Notification::info(tr("No terminal is running a command.")), cx);
      return;
    }
    let view = cx.new(|cx| crate::running_commands::RunningCommands::new(running, cx));
    window.open_dialog(cx, move |dialog, _, _| {
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(tr("Running commands"))
        .width(crate::components::MODAL_WIDE)
        .p_5()
        .child(view.clone())
    });
  }

  /// The shell that has the keyboard, else the first of the shown tab.
  pub(super) fn focused_terminal(&self, window: &Window, cx: &App) -> Option<Entity<Terminal>> {
    let panes = self.arrangement()?.current()?.panes();
    panes
      .iter()
      .find(|terminal| terminal.read(cx).focus_handle(cx).contains_focused(window, cx))
      .or(panes.first())
      .map(|terminal| (*terminal).clone())
  }

  /// A shell has the keyboard.
  pub(super) fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
    self.arrangement().is_some_and(|tabs| tabs.panes().iter().any(|terminal| terminal.read(cx).focus_handle(cx).contains_focused(window, cx)))
  }

  /// Gives the keyboard to a shell, once it is drawn.
  pub(super) fn focus_pane(&self, terminal: &Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let terminal = terminal.downgrade();
    window.defer(cx, move |window, cx| {
      if let Some(terminal) = terminal.upgrade() {
        terminal.read(cx).focus_handle(cx).focus(window, cx);
      }
    });
  }

  /// Gives the keyboard to the shell that should have it.
  pub(super) fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(terminal) = self.focused_terminal(window, cx) {
      self.focus_pane(&terminal, window, cx);
    }
  }

  /// Shows the project's terminals in the main area and puts the keyboard in the shell.
  pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    // Any other way of showing the terminals puts them where they were placed, not in the tab row.
    self.terminal_pane_tab = false;
    self.system_terminal = false;
    self.terminal_open = true;
    self.ensure_terminal(window, cx);
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// The Terminal command and its shortcut open terminals where they were last placed (at the right at first), or
  /// close again. The shells keep running.
  pub fn toggle_terminal(&mut self, _: &ToggleTerminal, window: &mut Window, cx: &mut Context<Self>) {
    if self.conversation_on_screen() {
      self.toggle_drawer(window, cx);
    } else if self.system_terminal {
      self.hide_terminal(window, cx);
    } else if self.terminal_open {
      // Leave the right panel open when the bottom terminal is hidden.
      self.terminal_open = false;
      self.focus_handle.focus(window, cx);
      cx.notify();
    } else {
      self.show_terminal(window, cx);
    }
  }

  /// Toggles the bottom dock, moving any terminal already visible elsewhere into it.
  pub(super) fn toggle_bottom_terminal(&mut self, _: &ToggleBottomTerminal, window: &mut Window, cx: &mut Context<Self>) {
    self.toggle_terminal_at(TerminalPlace::Bottom, window, cx);
  }

  /// Whether another page lies over the full terminal, so that it is open but not on screen.
  pub(super) fn full_terminal_covered(&self) -> bool {
    self.app_settings.is_some() || self.automations_open || self.composer.is_some() || self.shown_chat.is_some()
  }

  /// The rail's terminal: the computer's own, filling the window and starting in the home folder, whatever project is open. It leaves
  /// the project's terminals as they are.
  pub(super) fn show_full_terminal(&mut self, _: &ShowFullTerminal, window: &mut Window, cx: &mut Context<Self>) {
    // The button leads to a page, like the others of the rail, and does not toggle it: closing the terminal on a second click would
    // uncover whichever view the side panel last had. A terminal already on screen only takes the keyboard back.
    if self.system_terminal && !self.full_terminal_covered() {
      self.focus_terminal(window, cx);
      return;
    }
    self.leave_settings();
    self.app_settings = None;
    self.system_terminal = true;
    let Some(root) = self.terminal_root() else {
      self.system_terminal = false;
      window.push_notification(crate::failure(tr("Could not find your home folder.")), cx);
      return;
    };
    self.adopt_kept_terminals(&root, window, cx);
    if self.terminal_tabs.get(&root).is_none_or(Arrangement::is_empty) {
      if let Some(terminal) = self.start_terminal(root.clone(), window, cx) {
        self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal);
      }
    }
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// Hides a visible terminal in the requested place or moves the existing shells there.
  fn toggle_terminal_at(&mut self, place: TerminalPlace, window: &mut Window, cx: &mut Context<Self>) {
    if self.conversation_on_screen() {
      self.toggle_drawer(window, cx);
      return;
    }
    if self.projects.active.is_none() {
      window.push_notification(Notification::info(tr("Open a project to show its terminal.")), cx);
      return;
    }
    // Settings can cover the terminal; reveal the requested placement in that case.
    let settings_open = self.app_settings.is_some() || self.automations_open || self.composer.is_some() || self.shown_chat.is_some();
    if self.terminal_open && self.terminal_place == place && !settings_open {
      self.toggle_terminal(&ToggleTerminal, window, cx);
    } else {
      self.terminal_place = place;
      self.show_terminal(window, cx);
      self.remember_layout(cx);
    }
  }

  /// Move the terminals to the next place: from the bottom to the whole area, from there to the right, and from the right to the bottom.
  /// Closed terminals open at the bottom.
  pub(super) fn toggle_terminal_dock(&mut self, _: &crate::ToggleTerminalDock, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info(tr("Open a project to show its terminal.")), cx);
      return;
    }
    self.terminal_place = if !self.terminal_open || self.system_terminal {
      TerminalPlace::Bottom
    } else {
      match self.terminal_place {
        TerminalPlace::Bottom => TerminalPlace::Full,
        TerminalPlace::Full => TerminalPlace::Right,
        TerminalPlace::Right => TerminalPlace::Bottom,
      }
    };
    self.app_settings = None;
    self.show_terminal(window, cx);
    self.remember_layout(cx);
  }

  /// Whether `root` can take one more terminal tab. A project keeps as many tabs and panes as a saved layout can hold, so what is
  /// shown always comes back after a restart; when it is full the reason is returned for the caller to show.
  pub(super) fn tab_room(&self, root: &Path) -> Result<(), String> {
    let Some(tabs) = self.terminal_tabs.get(root) else { return Ok(()) };
    tabs.room_for_tab(ws_storage::MAX_TABS, ws_storage::MAX_PANES).map_err(Self::full_message)
  }

  /// The words for a bound that stopped a terminal from opening.
  fn full_message(full: Full) -> String {
    match full {
      Full::Tabs => trf("A project keeps up to {} terminal tabs. Close one to open another.", &[&ws_storage::MAX_TABS]),
      Full::Panes => trf("A project keeps up to {} terminal panes. Close one to open another.", &[&ws_storage::MAX_PANES]),
      Full::Depth => trf("Splits can be nested {} deep. Open a new tab instead, or close a split.", &[&ws_storage::MAX_LAYOUT_DEPTH]),
    }
  }

  /// A conversation, or one being written, is what the window shows: its terminals are in the drawer under it.
  fn conversation_on_screen(&self) -> bool {
    !self.system_terminal && self.app_settings.is_none() && (self.shown_chat.is_some() || self.composer.is_some())
  }

  /// Puts a shell that was just added where it can be seen: in the drawer of the conversation on screen, which stays, else in the
  /// terminals of the project.
  fn reveal_new_shell(&mut self) {
    if !self.conversation_on_screen() {
      self.leave_settings();
      self.terminal_open |= !self.system_terminal;
      return;
    }
    self.drawer_browser = None;
    self.panels.drawer = true;
  }

  /// Opens or closes the drawer of the conversation on screen.
  fn toggle_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.drawer_shown() {
      self.hide_terminal(window, cx);
    } else {
      self.show_drawer_terminal(window, cx);
    }
  }

  /// ⌘T: opens a shell in a tab of its own in the open project and shows the terminals.
  pub fn new_terminal(&mut self, _: &NewTerminal, window: &mut Window, cx: &mut Context<Self>) {
    // Asked for from a shell of the panel at the right, the new one opens beside it there.
    if self.shown_side_shell(cx).is_some_and(|terminal| terminal.read(cx).focus_handle(cx).contains_focused(window, cx)) {
      self.open_side_shell(window, cx);
      return;
    }
    self.drawer_browser = None;
    let Some(root) = self.terminal_root() else { return };
    self.adopt_kept_terminals(&root, window, cx);
    if let Err(reason) = self.tab_room(&root) {
      window.push_notification(crate::failure(reason), cx);
      return;
    }
    let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    self.reveal_new_shell();
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// Opens a tab connected over SSH. The text is `user@host[:port]` or the name of a saved connection; a new one is saved for next time.
  /// Authentication and the host key check are the user's own `ssh`, so no password or key is handled here.
  pub fn new_ssh_terminal(&mut self, _: &crate::NewSshTerminal, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.terminal_root() else { return };
    let saved = ws_storage::SshProfiles::load(&ws_storage::SshProfiles::default_path());
    let names: Vec<String> = saved.profiles.iter().map(|profile| profile.name.clone()).collect();
    let muted = cx.theme().muted_foreground;
    let known = names.clone();
    self.ask_name_with(
      tr("New SSH session"),
      tr("user@host or user@host:port"),
      tr("Uses your own ssh: its keys, agent and known hosts."),
      "",
      move |_, _| {
        (!known.is_empty())
          .then(|| Label::new(trf("Saved: {}", &[&(known.join(", "))])).text_size(crate::theme::FONT_SIZE_SM).text_color(muted).into_any_element())
      },
      window,
      cx,
      move |this, text, window, cx| {
        // Checked first, so that a full project does not save a connection it cannot open.
        this.tab_room(&root)?;
        let mut profiles = ws_storage::SshProfiles::load(&ws_storage::SshProfiles::default_path());
        // A saved name opens that connection; anything else is read as a new one.
        let profile = match profiles.profiles.iter().find(|profile| profile.name == text.trim()) {
          Some(profile) => profile.clone(),
          None => {
            let profile = ws_storage::SshProfile::parse(text)?;
            profiles.upsert(profile.clone());
            // Not being able to remember the connection must not stop it from opening.
            if let Err(error) = profiles.save(&ws_storage::SshProfiles::default_path()) {
              crate::failures::save_failed(tr("the connection"), error, cx);
            }
            profile
          }
        };
        let command = profile.command()?;
        let Some(terminal) = this.start_ssh(root.clone(), command, window, cx) else { return Ok(()) };
        this.terminal_tabs.entry(root.clone()).or_insert_with(Arrangement::new).add_tab(terminal.clone());
        this.reveal_new_shell();
        this.focus_pane(&terminal, window, cx);
        cx.notify();
        Ok(())
      },
    );
  }

  /// Starts `ssh` with `command` and titles the terminal after the destination, the last argument.
  fn start_ssh(&mut self, root: PathBuf, command: (String, Vec<String>), window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
    let launch = Launch { project: root.clone(), kind: ProcessKind::Shell };
    let terminal = self.start_program(root, Some(command.clone()), launch, "ssh", window, cx)?;
    let title = trf("ssh {}", &[&(command.1.last().map_or("", String::as_str))]);
    terminal.update(cx, |terminal, cx| terminal.connected_over_ssh(command, title.into(), cx));
    Some(terminal)
  }

  /// Splits a pane in two: a new shell beside it or below it, and it gets the keyboard.
  pub(crate) fn split_pane(&mut self, target: Entity<Terminal>, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.terminal_root() else { return };
    // The live arrangement keeps to the bounds of a saved layout; a split beyond them would be lost at the next launch.
    let room = self.terminal_tabs.get(&root).map_or(Ok(()), |tabs| tabs.room_to_split(&target, ws_storage::MAX_LAYOUT_DEPTH, ws_storage::MAX_PANES));
    if let Err(full) = room {
      window.push_notification(crate::failure(Self::full_message(full)), cx);
      return;
    }
    let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
    let tabs = self.terminal_tabs.entry(root).or_insert_with(Arrangement::new);
    if !tabs.split(&target, terminal.clone(), direction) {
      tabs.add_tab(terminal.clone());
    }
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// Replace the pane’s program in the same place: a new shell in the same folder, or the same SSH connection again.
  pub(crate) fn restart_pane(&mut self, target: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.terminal_root() else { return };
    let directory = target.read(cx).directory().filter(|directory| directory.is_dir()).unwrap_or_else(|| root.clone());
    let started = match target.read(cx).ssh_command() {
      Some(command) => self.start_ssh(directory, command, window, cx),
      None => self.start_terminal(directory, window, cx),
    };
    let Some(terminal) = started else { return };
    let replaced = self.terminal_tabs.get_mut(&root).is_some_and(|tabs| tabs.replace(&target, terminal.clone()));
    if !replaced {
      window.push_notification(crate::failure(tr("Could not restart this pane: it is not a shell of this project.")), cx);
      return;
    }
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// ⌘D: splits the shell that has the keyboard, side by side.
  pub fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
    if let (true, Some(terminal)) = (self.terminal_visible(), self.focused_terminal(window, cx)) {
      self.split_pane(terminal, Direction::Columns, window, cx);
    }
  }

  /// ⇧⌘D: splits the shell that has the keyboard, one above the other.
  pub fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
    if let (true, Some(terminal)) = (self.terminal_visible(), self.focused_terminal(window, cx)) {
      self.split_pane(terminal, Direction::Rows, window, cx);
    }
  }

  /// Lay the shown tab out as a preset, starting the shells it lacks; running shells stay.
  fn apply_terminal_preset(&mut self, preset: Preset, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.terminal_root().filter(|root| root.is_dir()) else { return };
    let shown = self.arrangement().and_then(Arrangement::current).map_or(0, |tab| tab.panes().len());
    let mut fresh = Vec::new();
    for _ in shown..preset.panes() {
      let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { break };
      fresh.push(terminal);
    }
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).arrange(preset, fresh);
    self.terminal_open |= !self.system_terminal;
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// Show the panes of this tab one per tab.
  pub(super) fn terminal_single_pane(&mut self, _: &crate::TerminalSinglePane, window: &mut Window, cx: &mut Context<Self>) {
    self.apply_terminal_preset(Preset::Single, window, cx);
  }

  /// Two terminals side by side.
  pub(super) fn terminal_two_columns(&mut self, _: &crate::TerminalTwoColumns, window: &mut Window, cx: &mut Context<Self>) {
    self.apply_terminal_preset(Preset::Columns, window, cx);
  }

  /// Two terminals, one above the other.
  pub(super) fn terminal_two_rows(&mut self, _: &crate::TerminalTwoRows, window: &mut Window, cx: &mut Context<Self>) {
    self.apply_terminal_preset(Preset::Rows, window, cx);
  }

  /// Four terminals in a grid.
  pub(super) fn terminal_grid(&mut self, _: &crate::TerminalGrid, window: &mut Window, cx: &mut Context<Self>) {
    self.apply_terminal_preset(Preset::Grid, window, cx);
  }

  /// Search the commands of the focused terminal.
  pub(super) fn show_command_history(&mut self, _: &crate::ShowCommandHistory, window: &mut Window, cx: &mut Context<Self>) {
    let Some(terminal) = self.focused_terminal(window, cx) else {
      window.push_notification(Notification::info(tr("Open a terminal first.")), cx);
      return;
    };
    let view = cx.new(|cx| crate::command_history::CommandHistory::new(&terminal, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
      dialog.centered_modal().title(tr("Command history")).width(crate::components::MODAL_WIDE).p_5().child(view.clone())
    });
  }

  /// Show the focused terminal's output with secrets removed, and save it where the user says.
  pub(super) fn export_terminal_output(&mut self, _: &crate::ExportTerminalOutput, window: &mut Window, cx: &mut Context<Self>) {
    let Some(terminal) = self.focused_terminal(window, cx) else {
      window.push_notification(Notification::info(tr("Open a terminal first.")), cx);
      return;
    };
    let text = Rc::new(terminal.read(cx).redacted_text());
    let lines: Rc<Vec<SharedString>> = Rc::new(text.lines().map(|line| line.to_owned().into()).collect());
    let folder = self.projects.active.clone().unwrap_or_default();
    window.open_dialog(cx, move |dialog, _, cx| {
      let (muted, mono) = (cx.theme().muted_foreground, cx.theme().mono_font_family.clone());
      let (text, folder, lines) = (text.clone(), folder.clone(), lines.clone());
      let list = uniform_list("export-lines", lines.len(), move |range, _, _| {
        range.map(|line| div().whitespace_nowrap().child(lines[line].clone())).collect()
      });
      dialog.centered_modal().title(tr("Export terminal output")).width(crate::components::MODAL_WIDE).p_5().child(
        v_flex()
          .gap_3()
          .child(
            Label::new(tr("Known secrets and token-like text are replaced with [redacted]. Read it through before you share it.")).text_color(muted),
          )
          .child(div().h_80().font_family(mono).text_size(crate::theme::FONT_SIZE_SM).child(list.size_full()))
          .child(h_flex().justify_end().child(Button::new("save-output").primary().label(tr("Save…")).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let selected = cx.prompt_for_new_path(&folder, Some("terminal-output.txt"));
            let text = text.to_string();
            window
              .spawn(cx, async move |cx| {
                let Ok(Ok(Some(destination))) = selected.await else { return };
                let written = cx.background_spawn(async move { std::fs::write(destination, text) }).await;
                let _ = cx.update(|window, cx| match written {
                  Ok(()) => window.push_notification(Notification::success(tr("The output was saved.")), cx),
                  Err(error) => window.push_notification(crate::failure(trf("Could not write the file: {error}", &[&error])), cx),
                });
              })
              .detach();
          }))),
      )
    });
  }

  /// Follows a device's log in a terminal tab of the open project, where it can be searched and copied from.
  pub(super) fn open_device_log(&mut self, command: (String, Vec<String>), title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.terminal_root() else {
      window.push_notification(Notification::info(tr("Open a project to show the device log.")), cx);
      return;
    };
    if let Err(reason) = self.tab_room(&root) {
      window.push_notification(crate::failure(reason), cx);
      return;
    }
    let launch = Launch { project: root.clone(), kind: ProcessKind::Shell };
    let Some(terminal) = self.start_program(root.clone(), Some(command), launch, tr("the device log"), window, cx) else { return };
    terminal.update(cx, |terminal, cx| terminal.set_title(title, cx));
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    self.reveal_new_shell();
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// Shows another tab of the terminals.
  pub(crate) fn select_terminal_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(root) = self.terminal_root() {
      if let Some(tabs) = self.terminal_tabs.get_mut(&root) {
        tabs.select(index);
      }
    }
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// Closes a tab of the terminals with all its panes: their shells stop.
  pub(crate) fn close_terminal_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(panes) = self.arrangement().and_then(|tabs| tabs.tabs.get(index)).map(|tab| tab.panes().into_iter().cloned().collect::<Vec<_>>()) else {
      return;
    };
    for terminal in panes {
      self.close_pane(terminal, window, cx);
    }
  }

  /// `above` with the terminals in a drawer under it while `open`. The line between them can be dragged, and a maximized drawer takes
  /// the whole height.
  pub(super) fn with_terminal_drawer(&self, above: AnyElement, open: bool, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
    if !open {
      return above;
    }
    let drawer = div().size_full().child(self.render_drawer(cx));
    if self.drawer_maximized {
      return drawer.into_any_element();
    }
    v_resizable("terminal-drawer-split")
      .child(resizable_panel().size_range(rem * 14.0..Pixels::MAX).child(above))
      .child(resizable_panel().size(rem * 18.).size_range(rem * 8.0..Pixels::MAX).child(drawer))
      .into_any_element()
  }

  /// Whether the terminals are in a drawer, under a conversation or under one being started.
  pub(super) fn drawer_shown(&self) -> bool {
    self.panels.drawer && (self.shown_chat.is_some() || self.composer.is_some())
  }

  /// Hides the terminals; the programs keep running. The keyboard goes back to the window, so shortcuts keep working.
  pub(crate) fn hide_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // The next drawer opens at its usual height.
    self.drawer_maximized = false;
    // Under a conversation the terminal is a drawer: hiding it closes the drawer and leaves the conversation where it is.
    if let Some(chat) = self.shown_chat.clone().filter(|_| self.panels.drawer) {
      self.panels.drawer = false;
      window.defer(cx, move |window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)));
      cx.notify();
      return;
    }
    // Under a new conversation too, the drawer closes and the box stays.
    if self.composer.is_some() && self.panels.drawer {
      self.toggle_composer_terminal(window, cx);
      self.composer_input.update(cx, |input, cx| input.focus(window, cx));
      return;
    }
    self.leave_settings();
    self.terminal_pane_tab = false;
    // The computer's own terminal gives way to what the project had on screen, its own terminals included.
    if self.system_terminal {
      self.system_terminal = false;
    } else {
      self.terminal_open = false;
    }
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// Puts a panel over the right side of the editor, without making the editor narrower. The panel has its own background and a line
  /// at its left, and takes the mouse so that clicks do not reach the editor under it. Its left edge is a grip: dragging it changes the
  /// width of the panel.
  pub(super) fn over_editor(&self, editor: AnyElement, panel: AnyElement, palette: &crate::theme::Colors, cx: &mut Context<Self>) -> AnyElement {
    div()
      .relative()
      .size_full()
      // The pointer decides the width: the panel reaches from it to the right edge of the area, within the limits.
      .on_drag_move::<DraggedPanelEdge>(cx.listener(|this, event: &DragMoveEvent<DraggedPanelEdge>, _, cx| {
        let widest = event.bounds.size.width * 0.9;
        let width = (event.bounds.right() - event.event.position.x).clamp(RIGHT_PANEL_MIN_WIDTH, widest.max(RIGHT_PANEL_MIN_WIDTH));
        if this.right_panel_width != width {
          this.right_panel_width = width;
          cx.notify();
        }
      }))
      .child(editor)
      .child(
        div()
          .absolute()
          .top_0()
          .right_0()
          .bottom_0()
          .w(self.right_panel_width)
          .max_w_full()
          .bg(crate::theme::surface(palette.background, cx))
          .border_l_1()
          .border_color(palette.border)
          .occlude()
          .child(panel)
          .child(
            div()
              .id("right-panel-grip")
              .absolute()
              .top_0()
              .bottom_0()
              .left_0()
              .w_1()
              .cursor_col_resize()
              .hover(|grip| grip.bg(palette.accent))
              .on_drag(DraggedPanelEdge, |_, _, _, cx| cx.new(|_| NoDragPreview)),
          ),
      )
      .into_any_element()
  }

  /// A full-width view is showing: the maximized terminals or the project settings. The sidebar, the editor and the status bar
  /// are hidden then.
  pub(super) fn full_area_open(&self) -> bool {
    let covering = self.automations_open || self.composer.is_some() || self.shown_chat.is_some();
    (self.terminal_visible() && self.shown_terminal_place() == TerminalPlace::Full) || covering
  }

  /// `⇧⌘M` in the terminals: opens the project list for the focused pane.
  pub fn mention_projects(&mut self, _: &MentionProjects, window: &mut Window, cx: &mut Context<Self>) {
    let target = if self.terminal_visible() { self.focused_terminal(window, cx) } else { None };
    if let Some(terminal) = target {
      self.pick_projects_to_mention(terminal, window, cx);
    }
  }

  /// The status bar's keyboard button: the shortcuts as the keymap has them now, in a dialog.
  pub(super) fn show_shortcuts(&mut self, _: &ShowShortcuts, window: &mut Window, cx: &mut Context<Self>) {
    window.open_dialog(cx, move |dialog, window, cx| {
      let palette = colors(cx);
      let terminal: [(&'static str, &dyn Action); 8] = [
        (tr("New tab"), &NewTerminal),
        (tr("Split right"), &SplitRight),
        (tr("Split down"), &SplitDown),
        (tr("Clear"), &ClearBuffer),
        (tr("Copy selection"), &CopySelection),
        (tr("Paste"), &PasteClipboard),
        (tr("Mention projects"), &MentionProjects),
        (tr("Hide the terminal"), &ToggleTerminal),
      ];
      let general: [(&'static str, &dyn Action); 7] = [
        (tr("Go to file"), &GoToFile),
        (tr("Command palette"), &OpenCommandPalette),
        (tr("Search in project"), &SearchProject),
        (tr("Save file"), &SaveFile),
        (tr("Close tab"), &CloseTab),
        (tr("Show or hide the terminal"), &ToggleTerminal),
        (tr("Settings"), &OpenSettings),
      ];
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("Keyboard shortcuts")).p_5().child(
        v_flex().gap_4().child(shortcut_section(tr("In the terminal"), &terminal, Some("Terminal"), &palette, window)).child(shortcut_section(
          tr("Everywhere"),
          &general,
          None,
          &palette,
          window,
        )),
      )
    });
  }

  /// Opens the project list: the ones ticked are written into the shell as paths.
  pub(super) fn pick_projects_to_mention(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let choices: Vec<MentionChoice> = self
      .projects
      .projects
      .iter()
      .map(|project| MentionChoice { path: project.path.clone(), name: project.name().into(), folder: display_path(&project.path).into() })
      .collect();
    if choices.is_empty() {
      window.push_notification(Notification::info(tr("Add a project to mention it in a terminal.")), cx);
      return;
    }
    let picker = cx.new(|cx| MentionPicker::new(choices, window, cx));
    self._dialog_subscription = Some(cx.subscribe_in(&picker, window, move |this, _, chosen: &ProjectsChosen, window, cx| {
      let text = ws_terminal::dropped_paths(chosen.0.iter().map(PathBuf::as_path));
      terminal.update(cx, |terminal, cx| terminal.insert_text(&text, cx));
      window.close_dialog(cx);
      this.focus_pane(&terminal, window, cx);
    }));
    let shown = picker.clone();
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("Mention projects")).p_5().child(shown.clone()));
    let focus = picker.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Takes a pane out, because its shell exited or it was closed: the shell stops, a tab left without panes goes, and when the
  /// open project has no shell left the main area goes back to the editor.
  pub(crate) fn close_pane(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let closing_terminal = self.arrangement().is_some_and(|tabs| tabs.panes().iter().any(|pane| **pane == terminal));
    self.script_terminal_closed(&terminal, cx);
    self.drop_side_shell(&terminal, window, cx);
    for tabs in self.terminal_tabs.values_mut() {
      tabs.remove(&terminal);
    }
    self.terminal_tabs.retain(|_, tabs| !tabs.is_empty());
    if self.terminal_visible() && closing_terminal {
      if self.arrangement().is_some() {
        self.focus_terminal(window, cx);
      } else if !self.conversation_on_screen() {
        self.toggle_terminal(&ToggleTerminal, window, cx);
      }
    }
    cx.notify();
  }
}

impl Workspace {
  /// Launch the active Node-compatible file in the inspector CLI inside a separate terminal tab.
  pub(super) fn debug_node_file(&mut self, _: &crate::DebugNodeFile, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let editor = self.focused_editor(window, cx).read(cx);
    let Some(file) = editor.active_file().filter(|path| path.starts_with(&root)).map(Path::to_path_buf) else {
      window.push_notification(Notification::info(tr("Open a JavaScript or TypeScript file in the project to debug it.")), cx);
      return;
    };
    if !file.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| matches!(ext, "js" | "mjs" | "cjs" | "ts" | "mts" | "cts")) {
      window.push_notification(Notification::info(tr("The Node debugger expects a Node-compatible JavaScript or TypeScript entry point.")), cx);
      return;
    }
    if editor.is_dirty(&file) {
      window.push_notification(Notification::info(tr("Save the file before starting the Node debugger.")), cx);
      return;
    }
    // Pass the file as a literal argument to Node and keep debugger input and output in its own terminal.
    if let Err(reason) = self.tab_room(&root) {
      window.push_notification(crate::failure(reason), cx);
      return;
    }
    self.system_terminal = false;
    let program = Some(("node".into(), vec!["inspect".into(), file.to_string_lossy().into_owned()]));
    let launch = Launch { project: root.clone(), kind: ProcessKind::Script };
    let Some(terminal) = self.start_program(root.clone(), program, launch, tr("the Node debugger"), window, cx) else { return };
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    self.leave_settings();
    self.terminal_open = true;
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }
}
