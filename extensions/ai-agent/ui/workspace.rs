//! Workspace contributions for agent sessions.

use super::*;

/// The agents the extension offers while it is running.
pub(super) fn enabled_agents(cx: &App) -> Vec<AgentKind> {
  if extensions::is_active(ws_ai_agent::ID, cx) {
    AgentKind::ALL.to_vec()
  } else {
    Vec::new()
  }
}

// Connect the agent panel to the shared terminal and workspace surfaces.
impl Workspace {
  /// Give the agent companion a chance to recover its daemon after a shell restart.
  pub(super) fn on_shell_restarted(&self, window: &mut Window, cx: &mut Context<Self>) {
    // Keep the new shell usable while the daemon responds or recovers.
    let work = cx.background_executor().spawn(async {
      let home = std::env::var_os("HOME").map(PathBuf::from);
      ws_ai_agent::daemon::recover_if_unresponsive(home.as_deref())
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

  /// The agent sessions of the open project.
  pub(super) fn agents(&self) -> Option<&AgentTabs<Entity<Terminal>>> {
    self.projects.active.as_ref().and_then(|root| self.agent_tabs.get(root))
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

  /// Whether the AI Agent extension is not running: then the view of the extensions opens, with a note, since that is where it is switched on.
  pub(super) fn agents_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if !enabled_agents(cx).is_empty() {
      return false;
    }
    self.sidebar_tab = SidebarTab::Extensions;
    window.push_notification(Notification::info("Switch on the AI Agent extension to use agents. It takes effect after a restart."), cx);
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
      .filter(|_| self.project_trusted(&root, cx))
      .and(self.project_config.agent_instructions.as_deref())
      .map(ws_ai_agent::agents::instructions_message);
    // Instructions written by the project reach the agent only when the user trusts the project.
    if self.project_config.agent_instructions.is_some() && message.is_none() && !self.project_trusted(&root, cx) {
      window.push_notification(Notification::info("This project's agent instructions were not sent. Trust the project to send them."), cx);
    }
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
    let Some(terminal) = self.start_program(cwd, Some(program), Launch { project: root.clone(), kind: ProcessKind::Agent }, kind.label(), window, cx)
    else {
      return false;
    };
    let active = self.projects.active.as_ref() == Some(&root);
    self.agent_tabs.entry(root).or_default().add(kind, terminal.clone(), worktree);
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

  /// The AI view, filling the main area. It is not a terminal window: a header names the project and holds one tab per
  /// session (agent icon and name) and a menu to start another agent, and with no session it shows the choice of agents.
  pub(super) fn render_agent_area(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    // The title-band toggle is always available, so offer installation inside the panel when needed.
    if enabled_agents(cx).is_empty() {
      return Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .title(EmptyTitle::new().child("AI agents"))
            .description(EmptyDescription::new().child("Install the AI Agent extension to start a session.")),
        )
        .child(
          Button::new("agent-open-extensions")
            .outline()
            .label("Open Extensions")
            .on_click(cx.listener(|this, _, window, cx| this.select_sidebar_tab(SidebarTab::Extensions, window, cx))),
        )
        .into_any_element();
    }
    let Some(root) = self.projects.active.clone() else {
      return Label::new("No project is open.").text_color(theme.muted_foreground).p_3().into_any_element();
    };
    let project = SharedString::from(root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
    let review = self.agent_review_button();
    let Some(tabs) = self.agents() else {
      return self.render_agent_empty(&project, review, cx);
    };
    let picker = self.agent_picker(false, cx);
    let strip_tabs = tabs.tabs.iter().enumerate().map(|(index, tab)| {
      let key = tab.session.entity_id().to_string();
      let close = Button::new(SharedString::from(format!("close-agent-tab-{key}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/x.svg").size_4())
        .tooltip("Close")
        .on_click(cx.listener(move |this, _, window, cx| {
          // The click must not also reach the tab and select it.
          cx.stop_propagation();
          this.close_agent_tab(index, window, cx);
        }));
      let label = h_flex().gap_1p5().items_center().child(Icon::empty().path(tab.kind.icon()).size_4()).child(
        tab
          .worktree
          .as_ref()
          .and_then(|path| path.parent()?.file_name())
          .map_or_else(|| tab.kind.label().to_owned(), |name| format!("{} · {}", tab.kind.label(), name.to_string_lossy())),
      );
      strip_tab(SharedString::from(format!("agent-tab-{key}")), label, index == tabs.active, close, cx)
        .on_click(cx.listener(move |this, _, window, cx| this.select_agent_tab(index, window, cx)))
    });
    let header = strip(cx)
      .child(h_flex().flex_1().min_w_0().h_full().children(strip_tabs))
      .child(div().px_1().child(picker))
      .child(review)
      .child(Label::new(project).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).pr_3());
    let shown = tabs.current().map(|tab| tab.session.clone());
    v_flex()
      .size_full()
      .child(header)
      .child(div().flex_1().min_h_0().bg(palette.background).children(shown))
      .child(shortcut_bar(vec![shortcut_hint("Mention projects", &MentionProjects, window), shortcut_hint("Hide", &ToggleAgents, window)], cx))
      .into_any_element()
  }

  /// Build the session selector for the project that owns the active agent.
  fn agent_picker(&self, only_worktrees: bool, cx: &App) -> AnyElement {
    let focus = self.focus_handle.clone();
    let busy = self.agent_worktree_task.is_some();
    let enabled_agents = enabled_agents(cx);
    Button::new("agent-new")
      .ghost()
      .small()
      .icon(Icon::empty().path("icons/plus.svg").size_4())
      .label(if only_worktrees { "New Worktree" } else { "New Session" })
      .dropdown_menu(move |menu, _, _| {
        enabled_agents.iter().copied().fold(menu, |menu, kind| {
          let (normal, isolated) = (focus.clone(), focus.clone());
          let menu = if only_worktrees {
            menu
          } else {
            menu.item(PopupMenuItem::new(kind.label()).icon(Icon::empty().path(kind.icon())).on_click(move |_, window, cx| match kind {
              AgentKind::Codex => normal.dispatch_action(&NewCodex, window, cx),
              AgentKind::Claude => normal.dispatch_action(&NewClaude, window, cx),
            }))
          };
          menu.item(PopupMenuItem::new(format!("{} in New Worktree", kind.label())).disabled(busy).on_click(move |_, window, cx| match kind {
            AgentKind::Codex => isolated.dispatch_action(&crate::NewCodexWorktree, window, cx),
            AgentKind::Claude => isolated.dispatch_action(&crate::NewClaudeWorktree, window, cx),
          }))
        })
      })
      .into_any_element()
  }

  /// Build the control that opens the agent session's Git comparison.
  fn agent_review_button(&self) -> Button {
    let focus = self.focus_handle.clone();
    Button::new("agent-review")
      .ghost()
      .small()
      .label("Agent Changes")
      .disabled(self.agent_review_task.is_some())
      .on_click(move |_, window, cx| focus.dispatch_action(&crate::ShowAgentChanges, window, cx))
  }

  /// The AI view with no session: entry points to start an agent or review earlier work.
  fn render_agent_empty(&self, project: &SharedString, review: Button, cx: &App) -> AnyElement {
    let buttons = enabled_agents(cx).into_iter().map(|kind| {
      let focus = self.focus_handle.clone();
      Button::new(SharedString::from(format!("agent-start-{}", kind.command())))
        .outline()
        .icon(Icon::empty().path(kind.icon()).size_4())
        .label(format!("Start {}", kind.label()))
        .tooltip(kind.description())
        .on_click(move |_, window, cx| match kind {
          AgentKind::Codex => focus.dispatch_action(&NewCodex, window, cx),
          AgentKind::Claude => focus.dispatch_action(&NewClaude, window, cx),
        })
    });
    Empty::new()
      .size_full()
      .child(
        EmptyHeader::new()
          .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/bot-message-square.svg")))
          .title(EmptyTitle::new().child("AI agents"))
          .description(EmptyDescription::new().child(SharedString::from(format!("Start Codex or Claude in {project}.")))),
      )
      .child(h_flex().gap_2().children(buttons))
      .child(h_flex().gap_2().child(self.agent_picker(true, cx)).child(review))
      .into_any_element()
  }
}
