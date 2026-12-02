//! Explorer, sidebar, activity bar, terminals and AI agent panes.

use super::*;

/// What the project's uncommitted changes mean for the Explorer: the changed files with their kind, and every folder that holds
/// one. Worked out once per frame, not per row.
#[derive(Default)]
pub(super) struct ExplorerMarks {
  files: HashMap<PathBuf, ws_git::ChangeKind>,
  folders: HashSet<PathBuf>,
}

impl Workspace {
  /// Compute the working-tree status marks shown beside Explorer entries.
  fn explorer_marks(&self) -> ExplorerMarks {
    let mut marks = ExplorerMarks::default();
    let (Some(root), Some(git)) = (self.projects.active.as_ref(), self.git.as_ref()) else { return marks };
    for change in &git.changes {
      let path = root.join(&change.path);
      for folder in path.ancestors().skip(1).take_while(|folder| folder.starts_with(root) && *folder != root.as_path()) {
        if !marks.folders.insert(folder.to_path_buf()) {
          break;
        }
      }
      marks.files.insert(path, change.kind);
    }
    marks
  }

  /// One line of the folder tree.
  pub(super) fn explorer_row(&self, row: &explorer::Row, marks: &ExplorerMarks, font_size: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let path = row.path.clone();
    let selected =
      if self.explorer_selection.is_empty() { self.selected_entry.as_ref() == Some(&row.path) } else { self.explorer_selection.contains(&row.path) };
    let dim = if row.ignored && !selected { 0.55 } else { 1. };
    // A changed file takes the color of its kind, and a folder that holds changed files the color of a modified one.
    let change_color = |kind: ws_git::ChangeKind| match kind {
      ws_git::ChangeKind::New => palette.new,
      ws_git::ChangeKind::Modified => palette.modified,
      ws_git::ChangeKind::Deleted => palette.deleted,
      ws_git::ChangeKind::Renamed => palette.renamed,
      ws_git::ChangeKind::Conflicted => palette.conflicted,
    };
    let changed = marks.files.get(&row.path).copied();
    let mark_color = if row.is_dir { marks.folders.contains(&row.path).then_some(palette.modified) } else { changed.map(change_color) };
    let icon_color = if selected { palette.explorer_selected_text } else { theme.muted_foreground };
    let open = self.expanded.contains(&row.path);
    let menu = self.explorer_menu(Some(row), cx);
    let highlighted_guide = self
      .hovered_folder
      .as_ref()
      .and_then(|(folder, depth)| (row.depth > *depth && row.path.starts_with(folder) && self.expanded.contains(folder)).then_some(*depth));
    h_flex()
      .id(SharedString::from(format!("entry-{}", row.path.display())))
      .w_full()
      .min_h_6()
      .gap_1p5()
      .pr_2()
      .py_0p5()
      .pl(INDENT * row.depth as f32 + rems(0.5))
      .relative()
      .items_center()
      .cursor_pointer()
      .when(selected, |entry| entry.bg(palette.explorer_selected))
      .when(!selected, |entry| entry.hover(|entry| entry.bg(palette.hover)))
      .child(div().size_4().flex_none().when(row.is_dir, |chevron| {
        chevron.child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_4().text_color(icon_color))
      }))
      .when(row.is_dir, |entry| entry.child(Icon::new(IconName::FolderClosed).size_4().text_color(icon_color).opacity(dim)))
      .when(!row.is_dir, |entry| entry.child(explorer_file_icon(&row.path, &palette).opacity(dim)))
      .child(
        Label::new(row.name.clone())
          .opacity(dim)
          .text_size(font_size)
          .line_height(relative(1.25))
          .when_some(mark_color, |label, color| label.text_color(color))
          .when(selected, |label| label.text_color(palette.explorer_selected_text))
          .flex_1()
          .min_w_0()
          .overflow_hidden()
          .whitespace_nowrap()
          .text_ellipsis(),
      )
      .when_some(mark_color.filter(|_| row.is_dir), |entry, color| entry.child(div().size_1p5().flex_none().rounded_full().bg(color)))
      .when_some(changed.zip(mark_color).filter(|_| !row.is_dir), |entry, (kind, color)| {
        entry.child(Label::new(kind.mark()).flex_none().text_size(FONT_SIZE_SM).text_color(color))
      })
      .children((0..row.depth).map(|depth| {
        let opacity = if highlighted_guide == Some(depth) { 0.5 } else { 0.15 };
        div().absolute().top_0().bottom_0().left(INDENT * depth as f32 + rems(1.)).w_px().bg(palette.control_border.opacity(opacity))
      }))
      .when(row.is_dir, |entry| {
        let folder = path.clone();
        let depth = row.depth;
        entry.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
          if *hovered {
            this.hovered_folder = Some((folder.clone(), depth));
            cx.notify();
          } else if this.hovered_folder.as_ref().is_some_and(|(path, _)| *path == folder) {
            this.hovered_folder = None;
            cx.notify();
          }
        }))
      })
      .when(!row.is_dir, |entry| {
        let hovered_path = path.clone();
        entry.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
          if !*hovered {
            if this.hovered_file.as_ref() == Some(&hovered_path) {
              this.hovered_file = None;
            }
            return;
          }
          this.hovered_file = Some(hovered_path.clone());
          let wanted = hovered_path.clone();
          cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOVER_PREPARE_DELAY).await;
            let _ = this.update_in(cx, |this, window, cx| {
              if this.hovered_file.as_ref() == Some(&wanted) {
                this.editor_for_path(&wanted, cx).update(cx, |editor, cx| editor.prefetch(&wanted, window, cx));
              }
            });
          })
          .detach();
        }))
      })
      .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
        let modifiers = event.modifiers();
        if modifiers.shift || modifiers.platform {
          this.select_entries(path.clone(), modifiers.shift, cx);
          return;
        }
        this.explorer_selection.clear();
        this.selection_anchor = Some(path.clone());
        if this.rows.iter().any(|row| row.path == path && row.is_dir) {
          this.selected_entry = Some(path.clone());
          this.toggle_folder(path.clone(), cx);
        } else {
          // A single click previews the file; a double click keeps it.
          this.open_file_as(path.clone(), event.click_count() < 2, window, cx);
        }
      }))
      .context_menu(menu)
  }

  /// Render the visible rows of the active project's Explorer and their actions.
  pub(super) fn render_explorer(&self, cx: &mut Context<Self>) -> impl IntoElement {
    // Only the lines in view are built, laid out and drawn: a project can have thousands of entries.
    let marks = self.explorer_marks();
    let list = uniform_list(
      "explorer-rows",
      self.rows.len(),
      cx.processor(move |this, range: Range<usize>, _, cx| {
        let rows: Vec<explorer::Row> = this.rows.get(range).map(<[explorer::Row]>::to_vec).unwrap_or_default();
        let font_size = px(this.settings.read(cx).preferences.explorer_font_size as f32);
        rows.iter().map(|row| div().w_full().child(this.explorer_row(row, &marks, font_size, cx)).into_any_element()).collect::<Vec<_>>()
      }),
    )
    .track_scroll(&self.explorer_scroll)
    .size_full();
    let rows = div()
      .id("explorer-viewport")
      .relative()
      .flex_1()
      .min_h_0()
      .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
        if !*hovered && this.hovered_folder.take().is_some() {
          cx.notify();
        }
      }))
      .child(list)
      .child(
        div().absolute().inset_0().child(
          Scrollbar::new(&self.explorer_scroll)
            .id("explorer-scrollbar")
            .axis(ScrollbarAxis::Vertical)
            // Shown while scrolling, faded out when idle.
            .mode(ScrollbarMode::Scrolling)
            .viewport_from_layout(),
        ),
      );
    let name = self
      .projects
      .projects
      .iter()
      .find(|project| self.projects.active.as_ref() == Some(&project.path))
      .map_or_else(|| SharedString::from(ws_product::NAME), |project| SharedString::from(project.name()));
    let action =
      |id: &'static str, icon: &'static str, tooltip: &'static str| Button::new(id).ghost().xsmall().icon(Icon::empty().path(icon)).tooltip(tooltip);
    let header = h_flex()
      .gap_1()
      .items_center()
      .pl_5()
      .pr_3()
      .id("explorer-header")
      .context_menu(self.explorer_menu(None, cx))
      .child(Label::new(name).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().overflow_hidden().text_ellipsis())
      .child(
        action("explorer-new-file", "icons/file-plus.svg", "New file").on_click(cx.listener(|this, _, window, cx| this.new_entry(false, window, cx))),
      )
      .child(
        action("explorer-new-folder", "icons/folder-plus.svg", "New folder")
          .on_click(cx.listener(|this, _, window, cx| this.new_entry(true, window, cx))),
      )
      .child(action("explorer-refresh", "icons/refresh-cw.svg", "Refresh").on_click(cx.listener(|this, _, _, cx| {
        this.refresh_with_explorer_reveal(None, cx);
      })))
      .child(
        action("explorer-collapse", "icons/list-chevrons-down-up.svg", "Collapse folders")
          .on_click(cx.listener(|this, _, _, cx| this.collapse_folders(cx))),
      );
    v_flex().flex_1().min_h_0().gap_2().child(header).child(rows).into_any_element()
  }

  /// The repository summary and the folder tree, under the row of view buttons.
  pub(super) fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
    let content = match self.sidebar_tab {
      SidebarTab::Explorer => self.render_explorer(cx).into_any_element(),
      SidebarTab::Search => self.render_project_search(cx),
      SidebarTab::Extensions => self.extensions_panel.clone().into_any_element(),
      SidebarTab::Contributed => match self.active_contributed() {
        Some(view) => view.view.clone().into_any_element(),
        None => Label::new("This extension is not available.").text_color(cx.theme().muted_foreground).p_3().into_any_element(),
      },
      SidebarTab::Git => match self.render_git(window, cx) {
        Some(git) => git.into_any_element(),
        None => Label::new("Not a Git repository").text_color(cx.theme().muted_foreground).p_3().into_any_element(),
      },
    };
    // The row that chooses the view is the sidebar's top, so the sidebar runs from the title band down to the window's bottom edge.
    v_flex().size_full().bg(colors(cx).rail).child(self.render_activity_row(cx)).child(
      v_flex()
        .flex_1()
        .min_h_0()
        .when(self.sidebar_tab == SidebarTab::Explorer, |sidebar| sidebar.pt_3())
        .when(self.sidebar_tab == SidebarTab::Search, |sidebar| sidebar.px_3().pt_3())
        .child(content),
    )
  }

  /// Show a view of the sidebar: Explorer reveals the open file, Extensions loads its list, and the editor and the sidebar come back
  /// when the terminals or the AI view were taking the main area.
  pub(super) fn select_sidebar_tab(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
    let entering_explorer = tab == SidebarTab::Explorer && self.sidebar_tab != tab;
    self.sidebar_tab = tab;
    self.hovered_folder = None;
    if tab == SidebarTab::Extensions {
      self.extensions_panel.update(cx, |panel, cx| panel.ensure_loaded(cx));
    }
    if entering_explorer {
      let active_file = self.focused_editor(window, cx).read(cx).active_file().map(Path::to_path_buf);
      if let (Some(root), Some(path)) = (self.projects.active.clone(), active_file) {
        self.show_explorer_entry(&root, path, ScrollStrategy::Nearest, cx);
      }
    }
    if self.full_area_open() {
      self.hide_terminal(window, cx);
    }
    cx.notify();
  }

  /// The Terminal and Extensions buttons at the right end of the title band, between the log button and the profile avatar. The
  /// terminal button shows a fading dot while a command is running in the open project.
  pub(super) fn render_title_tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let terminal_active = self.projects.active.as_ref().is_some_and(|root| self.project_has_terminal_activity(root, cx));
    let terminal = rail_button(
      "terminal-toggle",
      Icon::empty().path("icons/terminal.svg"),
      if terminal_active { "Terminal — command running" } else { "Terminal" },
      self.terminal_open,
      &palette,
      |_, window, cx| window.dispatch_action(Box::new(ToggleTerminal), cx),
    );
    let extensions = rail_button(
      "extensions-toggle",
      SidebarTab::Extensions.icon(),
      SidebarTab::Extensions.label(),
      self.sidebar_tab == SidebarTab::Extensions && !self.full_area_open(),
      &palette,
      move |_, window, cx| workspace.update(cx, |this, cx| this.select_sidebar_tab(SidebarTab::Extensions, window, cx)),
    );
    h_flex()
      .flex_none()
      .items_center()
      .child(div().relative().child(terminal).when(terminal_active, |button| {
        // A still dot that fades once in a while, instead of a spinner that redraws the window all the time.
        let dot = status_dot(cx).absolute().top_1().right_1().with_animation(
          ("terminal-pulse", self.terminal_pulse),
          Animation::new(TERMINAL_PULSE),
          |dot, delta| dot.opacity(1. - 0.7 * (delta * std::f32::consts::PI).sin()),
        );
        button.child(dot)
      }))
      .child(extensions)
  }

  /// The row of buttons at the top of the sidebar: one for each view (Explorer, Search, Git, the extensions' own) and the AI
  /// agents, in the order the user chose, then project settings, the open one marked. The buttons share the width of the row.
  /// Terminal and Extensions are in the title band. While the terminals, the AI view or the project settings fill the window the
  /// same row is drawn over the width the sidebar would have, so the buttons stay where they were.
  pub(super) fn render_activity_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let changed = self.git.as_ref().map_or(0, Summary::changed);
    // Each button sits in its own cell: the cells split the row evenly, and a badge can sit at a cell's corner.
    let cell = || div().relative().flex_1().h_full();
    let mut buttons: HashMap<String, AnyElement> = SidebarTab::ALL
      .into_iter()
      // The Extensions button is in the title band.
      .filter(|tab| *tab != SidebarTab::Extensions)
      .map(|tab| {
        let workspace = workspace.clone();
        let focus = self.focus_handle.clone();
        let button =
          activity_tab(tab.label(), tab.icon(), tab.label(), tab == self.sidebar_tab && !self.full_area_open(), &palette, move |_, window, cx| {
            if tab == SidebarTab::Search {
              focus.dispatch_action(&SearchProject, window, cx);
              return;
            }
            workspace.update(cx, |this, cx| this.select_sidebar_tab(tab, window, cx))
          });
        // The Git button shows how many files have changes, in a small blue circle at its top right.
        let badge = (tab == SidebarTab::Git && changed > 0).then(|| attention_dot(cx).absolute().top_1().right_1());
        (tab.id().to_string(), cell().child(button).children(badge).into_any_element())
      })
      .collect();
    let agents =
      activity_tab("agents-toggle", Icon::empty().path("icons/bot-message-square.svg"), "AI agents", self.agent_open, &palette, |_, window, cx| {
        window.dispatch_action(Box::new(ToggleAgents), cx)
      });
    // The AI view has a button only while the AI Agent extension is installed.
    if !extensions::enabled_agents(cx).is_empty() {
      buttons.insert("agents".to_string(), cell().child(agents).into_any_element());
    }
    // Each button an extension adds, while the extension is switched on.
    for contributed in &self.contributed {
      let (workspace, id) = (workspace.clone(), contributed.id.clone());
      let chosen = self.sidebar_tab == SidebarTab::Contributed && self.contributed_tab.as_ref() == Some(&contributed.id) && !self.full_area_open();
      let button = activity_tab(
        SharedString::from(format!("extension-{}", contributed.id)),
        Icon::empty().path(contributed.icon.clone()),
        contributed.title.clone(),
        chosen,
        &palette,
        move |_, window, cx| {
          let id = id.clone();
          workspace.update(cx, |this, cx| {
            this.sidebar_tab = SidebarTab::Contributed;
            this.contributed_tab = Some(id);
            this.hovered_folder = None;
            this.sync_contributed(cx);
            // The view of the sidebar and the editor come back when the terminals or the AI view were taking the main area.
            if this.full_area_open() {
              this.hide_terminal(window, cx);
            }
            cx.notify();
          })
        },
      );
      buttons.insert(contributed.id.clone(), cell().child(button).into_any_element());
    }
    let layout = self.settings.read(cx).preferences.activity_bar.clone();
    let ids = activity_ids(cx);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    // The project settings button ends the row; its badge sits at the cell's bottom right while something needs attention.
    let settings = {
      cell()
        .child(activity_tab(
          "project-settings-open",
          Icon::empty().path("icons/folder-cog.svg"),
          "Project settings",
          self.project_settings.is_some(),
          &palette,
          |_, window, cx| window.dispatch_action(Box::new(ToggleProjectSettings), cx),
        ))
        .children(self.project_settings_badge(cx).map(|badge| badge.bottom_0().right_0()))
    };
    h_flex()
      .flex_none()
      .items_center()
      .bg(palette.rail)
      .w_full()
      // The height includes the line under the row, so the row is as tall as the tab strip beside it and the two lines meet.
      .h_9()
      .border_b_1()
      .border_color(palette.border)
      .children(layout.visible(&ids).into_iter().filter_map(|id| buttons.remove(id)))
      .child(settings)
  }

  /// The small warning at the corner of the project settings entry: while the repository of the open project has another name on
  /// its service it opens the project settings, and while an account has a permission problem it opens Accounts. The caller
  /// places it. `None` when nothing needs attention.
  fn project_settings_badge(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let attention = self.settings.read(cx).accounts.items.iter().any(|account| account.issue.is_some());
    let remote_renamed = self.projects.active.as_ref().is_some_and(|root| self.renamed_remotes.contains_key(root));
    // The shared look of both warnings; they differ in their id, their tooltip and what a click opens.
    let badge = |id: &'static str| {
      div()
        .id(id)
        .absolute()
        .size_4()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .bg(theme.warning)
        .child(Icon::empty().path("icons/triangle-alert.svg").size_3().text_color(palette.on_accent))
    };
    // An account problem comes first: it blocks more than a renamed remote does.
    if attention {
      Some(
        badge("account-attention")
          .tooltip(|window, cx| Tooltip::new("An account needs attention").build(window, cx))
          .on_click(cx.listener(|this, _, window, cx| this.open_settings_page("Accounts", window, cx))),
      )
    } else if remote_renamed {
      Some(
        badge("remote-renamed")
          .tooltip(|window, cx| Tooltip::new("The repository was renamed: sync it in the project settings").build(window, cx))
          .on_click(cx.listener(|this, _, window, cx| {
            if let Some(path) = this.projects.active.clone() {
              this.open_project_settings(&path, window, cx);
            }
          })),
      )
    } else {
      None
    }
  }

  /// The terminals, filling the main area like a terminal window: a tab strip when there are several tabs, and the panes of the
  /// shown tab, split side by side or one above the other, each with a small header when there is more than one.
  pub(super) fn render_terminal_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (Some(root), Some(arrangement)) = (self.projects.active.clone(), self.arrangement()) else {
      return Label::new("No project is open.").text_color(theme.muted_foreground).p_3().into_any_element();
    };
    let Some(node) = arrangement.current().cloned() else {
      return Label::new("No terminal is open.").text_color(theme.muted_foreground).p_3().into_any_element();
    };
    let strip = (arrangement.tabs.len() > 1).then(|| {
      let tabs = arrangement.tabs.iter().enumerate().map(|(index, tab)| {
        let first = tab.panes().first().cloned();
        let label = first.as_ref().map(|terminal| terminal.read(cx).title()).unwrap_or_default();
        let key = first.map_or_else(|| index.to_string(), |terminal| terminal.entity_id().to_string());
        let close = Button::new(SharedString::from(format!("close-terminal-tab-{key}")))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/x.svg").size_4())
          .tooltip("Close")
          .on_click(cx.listener(move |this, _, window, cx| {
            // The click must not also reach the tab and select it.
            cx.stop_propagation();
            this.close_terminal_tab(index, window, cx);
          }));
        strip_tab(SharedString::from(format!("terminal-tab-{key}")), label, index == arrangement.active, close, cx)
          .on_click(cx.listener(move |this, _, window, cx| this.select_terminal_tab(index, window, cx)))
      });
      strip(cx).child(h_flex().flex_1().min_w_0().h_full().children(tabs)).child(
        Button::new("terminal-new-tab")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/plus.svg").size_4())
          .tooltip("New terminal tab")
          .mx_2()
          .on_click(cx.listener(|this, _, window, cx| this.new_terminal(&NewTerminal, window, cx))),
      )
    });
    let headers = node.panes().len() > 1;
    v_flex()
      .size_full()
      .children(strip)
      .child(div().flex_1().min_h_0().child(self.render_pane_node(&node, headers, &root.to_string_lossy(), cx)))
      .into_any_element()
  }

  /// The AI view, filling the main area. It is not a terminal window: a header names the project and holds one tab per
  /// session (agent icon and name) and a menu to start another agent, and with no session it shows the choice of agents.
  pub(super) fn render_agent_area(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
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
    let enabled_agents = extensions::enabled_agents(cx);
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
    let buttons = extensions::enabled_agents(cx).into_iter().map(|kind| {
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

  /// A part of a tab: a pane, or two parts split by a divider that can be dragged.
  pub(super) fn render_pane_node(&self, node: &Node<Entity<Terminal>>, headers: bool, key: &str, cx: &mut Context<Self>) -> AnyElement {
    match node {
      Node::Pane(terminal) => self.render_pane(terminal, headers, cx),
      Node::Split { id, direction, first, second } => {
        let id = SharedString::from(format!("terminal-split-{key}-{id}"));
        let group = match direction {
          Direction::Columns => h_resizable(id),
          Direction::Rows => v_resizable(id),
        };
        group
          .child(resizable_panel().child(self.render_pane_node(first, headers, key, cx)))
          .child(resizable_panel().child(self.render_pane_node(second, headers, key, cx)))
          .into_any_element()
      }
    }
  }

  /// One shell, with a header (close, title, menu) when the tab has several panes.
  pub(super) fn render_pane(&self, terminal: &Entity<Terminal>, headers: bool, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let workspace = cx.entity();
    let header = headers.then(|| {
      let (close, menu_terminal) = (terminal.clone(), terminal.clone());
      let (close_workspace, menu_workspace) = (workspace.clone(), workspace.clone());
      h_flex()
        .id(SharedString::from(format!("terminal-header-{}", terminal.entity_id())))
        .flex_none()
        .gap_1()
        .px_1()
        .py_0p5()
        .items_center()
        .bg(palette.surface_alt)
        .border_b_1()
        .border_color(palette.border)
        .child(
          Button::new(SharedString::from(format!("terminal-close-{}", terminal.entity_id())))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/x.svg").size_4())
            .tooltip("Close")
            .on_click(move |_, window, cx| close_workspace.update(cx, |this, cx| this.close_pane(close.clone(), window, cx))),
        )
        .child(
          Label::new(terminal.read(cx).title())
            .flex_1()
            .min_w_0()
            .text_size(FONT_SIZE_SM)
            .text_color(theme.muted_foreground)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis(),
        )
        .child(
          Button::new(SharedString::from(format!("terminal-menu-{}", terminal.entity_id())))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/ellipsis.svg").size_4())
            .tooltip("More")
            .dropdown_menu(move |menu, _, _| {
              let (tab, vertical, horizontal, restart, daemon, close) = (
                menu_workspace.clone(),
                menu_workspace.clone(),
                menu_workspace.clone(),
                menu_workspace.clone(),
                menu_workspace.clone(),
                menu_workspace.clone(),
              );
              let (vertical_terminal, horizontal_terminal, restart_terminal, close_terminal) =
                (menu_terminal.clone(), menu_terminal.clone(), menu_terminal.clone(), menu_terminal.clone());
              menu
                .item(
                  PopupMenuItem::new("New Tab").on_click(move |_, window, cx| tab.update(cx, |this, cx| this.new_terminal(&NewTerminal, window, cx))),
                )
                .separator()
                .item(PopupMenuItem::new("Split Pane Vertically").on_click(move |_, window, cx| {
                  vertical.update(cx, |this, cx| this.split_pane(vertical_terminal.clone(), Direction::Columns, window, cx))
                }))
                .item(PopupMenuItem::new("Split Pane Horizontally").on_click(move |_, window, cx| {
                  horizontal.update(cx, |this, cx| this.split_pane(horizontal_terminal.clone(), Direction::Rows, window, cx))
                }))
                .separator()
                .item(
                  PopupMenuItem::new("Restart Session")
                    .on_click(move |_, window, cx| restart.update(cx, |this, cx| this.restart_pane(restart_terminal.clone(), window, cx))),
                )
                .item(
                  PopupMenuItem::new("Restart Codex Daemon")
                    .on_click(move |_, window, cx| daemon.update(cx, |this, cx| this.restart_codex_daemon(window, cx))),
                )
                .separator()
                .item(
                  PopupMenuItem::new("Close")
                    .on_click(move |_, window, cx| close.update(cx, |this, cx| this.close_pane(close_terminal.clone(), window, cx))),
                )
            }),
        )
    });
    v_flex().size_full().children(header).child(div().flex_1().min_h_0().child(terminal.clone())).into_any_element()
  }
}
