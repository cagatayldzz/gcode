//! Terminal tabs, AI agent tabs and pane layout.

use super::*;
use crate::{CopySelection, GoToFile, OpenCommandPalette, PasteClipboard, SaveFile, SearchProject, ShowShortcuts};

impl Workspace {
  /// The tabs of the open project's shells.
  pub(super) fn arrangement(&self) -> Option<&Arrangement<Entity<Terminal>>> {
    self.projects.active.as_ref().and_then(|root| self.terminal_tabs.get(root))
  }

  /// Check whether a terminal in the project has foreground work.
  pub(super) fn project_has_terminal_activity(&self, root: &Path, cx: &App) -> bool {
    self.terminal_tabs.get(root).is_some_and(|tabs| tabs.panes().iter().any(|terminal| terminal.read(cx).has_foreground_job()))
  }

  /// Starts a shell in the open project if it has none: a project is not left without one.
  pub(super) fn ensure_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    // A shell cannot start in a folder that is gone; the project's page says so instead.
    if !root.is_dir() {
      return;
    }
    if self.terminal_tabs.get(&root).is_none_or(Arrangement::is_empty) {
      if let Some(terminal) = self.start_terminal(root.clone(), window, cx) {
        self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal);
      }
    }
  }

  /// Starts a shell in `root`; the caller puts it in a tab or a pane.
  pub(super) fn start_terminal(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
    self.start_program(root, None, "a shell", window, cx)
  }

  /// Starts `program` in `root` (the login shell for `None`); `what` names it in the notification when it cannot start.
  pub(super) fn start_program(
    &mut self,
    root: PathBuf,
    program: Option<(String, Vec<String>)>,
    what: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<Entity<Terminal>> {
    let started = match Terminal::start(root, program, cx) {
      Ok(started) => started,
      Err(error) => {
        window.push_notification(crate::failure(format!("Could not start {what}: {error}")), cx);
        return None;
      }
    };
    let terminal = cx.new(|cx| Terminal::new(started, cx));
    self._terminal_subscriptions.push(cx.subscribe_in(&terminal, window, |this, terminal, exited: &TerminalExited, window, cx| {
      if !this.script_exited(terminal, exited.0, window, cx) {
        this.close_pane(terminal.clone(), window, cx);
      }
    }));
    self._terminal_subscriptions.push(cx.subscribe(&terminal, |_, _, _: &TerminalActivityChanged, cx| cx.notify()));
    Some(terminal)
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

  /// Shows the terminals in the main area and puts the keyboard in the shell.
  pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_project_settings();
    self.terminal_open = true;
    // A bottom terminal shares the window with agents; right and full placements need that space.
    self.agent_open &= self.terminal_place == TerminalPlace::Bottom;
    self.ensure_terminal(window, cx);
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// The Terminal command and its shortcut open terminals where they were last placed (at the right at first), or
  /// close again. The shells keep running.
  pub fn toggle_terminal(&mut self, _: &ToggleTerminal, window: &mut Window, cx: &mut Context<Self>) {
    if self.terminal_open {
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

  /// Toggles the rail's full-area terminal without changing the bottom panel command.
  pub(super) fn toggle_full_terminal(&mut self, _: &ToggleFullTerminal, window: &mut Window, cx: &mut Context<Self>) {
    self.toggle_terminal_at(TerminalPlace::Full, window, cx);
  }

  /// Hides a visible terminal in the requested place or moves the existing shells there.
  fn toggle_terminal_at(&mut self, place: TerminalPlace, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info("Open a project to show its terminal."), cx);
      return;
    }
    // Settings can cover the terminal; reveal the requested placement in that case.
    let settings_open = self.project_settings.is_some() || self.app_settings.is_some();
    if self.terminal_open && self.terminal_place == place && !settings_open {
      self.toggle_terminal(&ToggleTerminal, window, cx);
    } else {
      self.terminal_place = place;
      self.show_terminal(window, cx);
    }
  }

  /// Move the terminals to the next place: from the bottom to the whole area, from there to the right, and from the right to the bottom.
  /// Closed terminals open at the bottom.
  pub(super) fn toggle_terminal_dock(&mut self, _: &crate::ToggleTerminalDock, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info("Open a project to show its terminal."), cx);
      return;
    }
    self.terminal_place = if !self.terminal_open {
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
  }

  /// ⌘T: opens a shell in a tab of its own in the open project and shows the terminals.
  pub fn new_terminal(&mut self, _: &NewTerminal, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    self.leave_project_settings();
    self.terminal_open = true;
    // Match the space-sharing rule for terminals opened from the toolbar.
    self.agent_open &= self.terminal_place == TerminalPlace::Bottom;
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// Splits a pane in two: a new shell beside it or below it, and it gets the keyboard.
  pub(crate) fn split_pane(&mut self, target: Entity<Terminal>, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
    let tabs = self.terminal_tabs.entry(root).or_insert_with(Arrangement::new);
    if !tabs.split(&target, terminal.clone(), direction) {
      tabs.add_tab(terminal.clone());
    }
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// Replaces the pane's shell in the same place and folder and checks whether the managed Codex daemon needs recovery.
  pub(crate) fn restart_pane(&mut self, target: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let directory = target.read(cx).directory().filter(|directory| directory.is_dir()).unwrap_or_else(|| root.clone());
    let Some(terminal) = self.start_terminal(directory, window, cx) else { return };
    let replaced = self.terminal_tabs.get_mut(&root).is_some_and(|tabs| tabs.replace(&target, terminal.clone()));
    if !replaced {
      window.push_notification(crate::failure("Could not restart this pane: it is not a shell of this project."), cx);
      return;
    }
    self.focus_pane(&terminal, window, cx);
    cx.notify();

    // Keep the new shell usable while the daemon responds or recovers.
    let work = cx.background_executor().spawn(async {
      let home = std::env::var_os("HOME").map(PathBuf::from);
      crate::daemon::recover_if_unresponsive(home.as_deref())
    });
    cx.spawn_in(window, async move |_, cx| {
      let result = work.await;
      let _ = cx.update(|window, cx| match result {
        Ok(true) => window.push_notification(Notification::success("The Codex daemon was restarted. Start Codex again in the pane."), cx),
        Ok(false) => {}
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// ⌘D: splits the shell that has the keyboard, side by side.
  pub fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
    if let (true, Some(terminal)) = (self.terminal_open, self.focused_terminal(window, cx)) {
      self.split_pane(terminal, Direction::Columns, window, cx);
    }
  }

  /// ⇧⌘D: splits the shell that has the keyboard, one above the other.
  pub fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
    if let (true, Some(terminal)) = (self.terminal_open, self.focused_terminal(window, cx)) {
      self.split_pane(terminal, Direction::Rows, window, cx);
    }
  }

  /// Shows another tab of the terminals.
  pub(crate) fn select_terminal_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(root) = self.projects.active.clone() {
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

  /// Hides the terminals and the AI view; the programs keep running. The keyboard goes back to the window, so shortcuts keep working.
  pub(crate) fn hide_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_project_settings();
    self.terminal_open = false;
    self.agent_open = false;
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// The agent sessions of the open project.
  pub(super) fn agents(&self) -> Option<&AgentTabs<Entity<Terminal>>> {
    self.projects.active.as_ref().and_then(|root| self.agent_tabs.get(root))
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
          .bg(palette.background)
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
    (self.terminal_open && self.terminal_place == TerminalPlace::Full) || self.project_settings.is_some() || self.app_settings.is_some()
  }

  /// Gives the keyboard to the shown agent session, once it is drawn.
  pub(super) fn focus_agent(&self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(tab) = self.agents().and_then(AgentTabs::current) {
      self.focus_pane(&tab.session, window, cx);
    }
  }

  /// Toggles the right AI panel from the title band or shortcut.
  pub fn toggle_agents(&mut self, _: &ToggleAgents, window: &mut Window, cx: &mut Context<Self>) {
    if self.agent_open {
      // Close only the right panel so a visible bottom terminal can stay in place.
      self.agent_open = false;
      self.focus_handle.focus(window, cx);
    } else {
      self.leave_project_settings();
      self.terminal_open &= self.terminal_place == TerminalPlace::Bottom;
      self.agent_open = true;
      self.focus_agent(window, cx);
    }
    cx.notify();
  }

  /// Whether the AI Agent extension is missing: then the view of the extensions opens, with a note, since that is where it is installed.
  pub(super) fn agents_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if !extensions::enabled_agents(cx).is_empty() {
      return false;
    }
    self.sidebar_tab = SidebarTab::Extensions;
    self.extensions_panel.update(cx, |panel, cx| panel.ensure_loaded(cx));
    window.push_notification(Notification::info("Install the AI Agent extension to use agents."), cx);
    cx.notify();
    true
  }

  /// Open a Codex session in the active project.
  pub fn new_codex(&mut self, _: &NewCodex, window: &mut Window, cx: &mut Context<Self>) {
    self.new_agent(AgentKind::Codex, window, cx);
  }

  /// Open a Claude session in the active project.
  pub fn new_claude(&mut self, _: &NewClaude, window: &mut Window, cx: &mut Context<Self>) {
    self.new_agent(AgentKind::Claude, window, cx);
  }

  /// Starts an agent in a tab of its own in the open project and shows the AI view. It runs in the user's login shell, so
  /// the PATH of their shell finds it.
  pub(super) fn new_agent(&mut self, kind: AgentKind, window: &mut Window, cx: &mut Context<Self>) {
    if self.agents_missing(window, cx) {
      return;
    }
    let Some(root) = self.projects.active.clone() else { return };
    self.start_agent_tab(root, kind, None, window, cx);
  }

  /// Start the selected agent and retain its terminal in the project session list.
  pub(super) fn start_agent_tab(
    &mut self,
    root: PathBuf,
    kind: AgentKind,
    worktree: Option<PathBuf>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".to_owned());
    let mut arguments = vec!["-l".into(), "-i".into(), "-c".into()];
    // The project's own instructions for agents (`agents.md` in its config folder) are the first message of the session.
    let message = self
      .projects
      .active
      .as_ref()
      .filter(|active| **active == root)
      .and(self.project_config.agent_instructions.as_deref())
      .map(crate::agents::instructions_message);
    if let Some(checkout) = &worktree {
      let Some(checkout) = checkout.to_str() else {
        window.push_notification(crate::failure("The agent worktree path is not valid UTF-8."), cx);
        return false;
      };
      // Preserve the worktree after loading login settings, which can change the directory or set Git overrides.
      arguments.push(format!(
        "unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_PREFIX GIT_IMPLICIT_WORK_TREE; cd -- \"$1\" || exit; {}",
        if message.is_some() { kind.shell_line_with_message() } else { kind.shell_line() }
      ));
      arguments.extend(["agent".into(), checkout.into()]);
      arguments.extend(message);
    } else if let Some(message) = message {
      arguments.push(kind.shell_line_with_message());
      arguments.extend(["agent".into(), root.to_string_lossy().into_owned(), message]);
    } else {
      arguments.push(kind.shell_line());
    }
    let program = (shell, arguments);
    let cwd = worktree.clone().unwrap_or_else(|| root.clone());
    let Some(terminal) = self.start_program(cwd, Some(program), kind.label(), window, cx) else { return false };
    let active = self.projects.active.as_ref() == Some(&root);
    self.agent_tabs.entry(root).or_insert_with(AgentTabs::new).add(kind, terminal.clone(), worktree);
    if active {
      self.leave_project_settings();
      // Keep the bottom terminal visible while the new session opens at the right.
      self.terminal_open &= self.terminal_place == TerminalPlace::Bottom;
      self.agent_open = true;
      self.focus_pane(&terminal, window, cx);
    }
    cx.notify();
    true
  }

  /// `⇧⌘M` in the AI view or in the terminals: opens the project list for the shown session or the focused pane.
  pub fn mention_projects(&mut self, _: &MentionProjects, window: &mut Window, cx: &mut Context<Self>) {
    // When both panels are open, use the panel that owns keyboard focus.
    let target = if self.agent_open && !self.terminal_focused(window, cx) {
      self.agents().and_then(AgentTabs::current).map(|tab| tab.session.clone())
    } else if self.terminal_open {
      self.focused_terminal(window, cx)
    } else {
      None
    };
    if let Some(terminal) = target {
      self.pick_projects_to_mention(terminal, window, cx);
    }
  }

  /// The status bar's keyboard button: the shortcuts as the keymap has them now, in a dialog.
  pub(super) fn show_shortcuts(&mut self, _: &ShowShortcuts, window: &mut Window, cx: &mut Context<Self>) {
    window.open_dialog(cx, move |dialog, window, cx| {
      let palette = colors(cx);
      let terminal: [(&'static str, &dyn Action); 8] = [
        ("New tab", &NewTerminal),
        ("Split right", &SplitRight),
        ("Split down", &SplitDown),
        ("Clear", &ClearBuffer),
        ("Copy selection", &CopySelection),
        ("Paste", &PasteClipboard),
        ("Mention projects", &MentionProjects),
        ("Hide the terminal", &ToggleTerminal),
      ];
      let general: [(&'static str, &dyn Action); 8] = [
        ("Go to file", &GoToFile),
        ("Command palette", &OpenCommandPalette),
        ("Search in project", &SearchProject),
        ("Save file", &SaveFile),
        ("Close tab", &CloseTab),
        ("Show or hide the terminal", &ToggleTerminal),
        ("Show or hide the AI view", &ToggleAgents),
        ("Settings", &OpenSettings),
      ];
      dialog.centered_modal().title("Keyboard shortcuts").width(px(440.)).p_5().child(
        v_flex().gap_4().child(shortcut_section("In the terminal", &terminal, Some("Terminal"), &palette, window)).child(shortcut_section(
          "Everywhere",
          &general,
          None,
          &palette,
          window,
        )),
      )
    });
  }

  /// Opens the project list: the ones ticked are written into the prompt of the agent as paths.
  pub(super) fn pick_projects_to_mention(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let choices: Vec<MentionChoice> = self
      .projects
      .projects
      .iter()
      .map(|project| MentionChoice { path: project.path.clone(), name: project.name().into(), folder: display_path(&project.path).into() })
      .collect();
    if choices.is_empty() {
      window.push_notification(Notification::info("Add a project to mention it in an agent."), cx);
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
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("Mention projects").width(px(440.)).p_5().child(shown.clone()));
    let focus = picker.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Activate an agent session and give its terminal keyboard focus.
  pub(super) fn select_agent_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(root) = self.projects.active.clone() {
      if let Some(tabs) = self.agent_tabs.get_mut(&root) {
        tabs.select(index);
      }
    }
    self.focus_agent(window, cx);
    cx.notify();
  }

  /// Closes an agent session: the agent stops.
  pub(super) fn close_agent_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(session) = self.agents().and_then(|tabs| tabs.tabs.get(index)).map(|tab| tab.session.clone()) {
      self.close_pane(session, window, cx);
    }
  }

  /// Takes a pane out, because its shell exited or it was closed: the shell stops, a tab left without panes goes, and when the
  /// open project has no shell left the main area goes back to the editor.
  pub(crate) fn close_pane(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    // Closing an agent session must leave a separately docked terminal and its focus alone.
    let closing_terminal = self.arrangement().is_some_and(|tabs| tabs.panes().iter().any(|pane| **pane == terminal));
    let closing_focused_agent = self.agent_open
      && self.agents().and_then(AgentTabs::current).is_some_and(|tab| tab.session == terminal)
      && terminal.read(cx).focus_handle(cx).contains_focused(window, cx);
    self.script_terminal_closed(&terminal, cx);
    for tabs in self.terminal_tabs.values_mut() {
      tabs.remove(&terminal);
    }
    self.terminal_tabs.retain(|_, tabs| !tabs.is_empty());
    for tabs in self.agent_tabs.values_mut() {
      tabs.remove(&terminal);
    }
    self.agent_tabs.retain(|_, tabs| !tabs.is_empty());
    // The AI view stays open when its last session ends: it shows the choice of agents again.
    if closing_focused_agent {
      if self.agents().is_some() {
        self.focus_agent(window, cx);
      } else {
        self.focus_handle.focus(window, cx);
      }
    }
    if self.terminal_open && closing_terminal {
      if self.arrangement().is_some() {
        self.focus_terminal(window, cx);
      } else {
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
      window.push_notification(Notification::info("Open a JavaScript or TypeScript file in the project to debug it."), cx);
      return;
    };
    if !file.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| matches!(ext, "js" | "mjs" | "cjs" | "ts" | "mts" | "cts")) {
      window.push_notification(Notification::info("The Node debugger expects a Node-compatible JavaScript or TypeScript entry point."), cx);
      return;
    }
    if editor.is_dirty(&file) {
      window.push_notification(Notification::info("Save the file before starting the Node debugger."), cx);
      return;
    }
    // Pass the file as a literal argument to Node and keep debugger input and output in its own terminal.
    let program = Some(("node".into(), vec!["inspect".into(), file.to_string_lossy().into_owned()]));
    let Some(terminal) = self.start_program(root.clone(), program, "the Node debugger", window, cx) else { return };
    self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal.clone());
    self.leave_project_settings();
    self.terminal_open = true;
    self.agent_open &= self.terminal_place == TerminalPlace::Bottom;
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }
}
