//! Explorer, sidebar, activity bar, terminals and AI agent panes.

use super::*;

/// A view that can be a tab in the tab row of the side panel.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum PaneTab {
  Files,
  Changes,
  Search,
  Extensions,
  /// The project's terminals.
  Terminal,
  /// A view an extension adds, by its id.
  Contributed(String),
}

/// The home folder, to show it as a tilde in the list of shells.
fn dirs_home() -> Option<PathBuf> {
  std::env::var_os("HOME").map(PathBuf::from)
}

impl Workspace {
  /// The tab the side panel shows now.
  fn current_pane_tab(&self) -> PaneTab {
    if self.terminal_pane_tab && self.terminal_visible() && !self.terminal_in_split() {
      return PaneTab::Terminal;
    }
    match self.sidebar_tab {
      SidebarTab::Explorer => PaneTab::Files,
      SidebarTab::Git => PaneTab::Changes,
      SidebarTab::Search => PaneTab::Search,
      SidebarTab::Extensions => PaneTab::Extensions,
      SidebarTab::Contributed => PaneTab::Contributed(self.contributed_tab.clone().unwrap_or_default()),
    }
  }

  /// The title and icon of a tab, or `None` when its extension is switched off.
  fn pane_tab_look(&self, tab: &PaneTab) -> Option<(SharedString, SharedString)> {
    Some(match tab {
      PaneTab::Files => ("Files".into(), "icons/copy.svg".into()),
      PaneTab::Changes => ("Changes".into(), "icons/git-compare.svg".into()),
      PaneTab::Search => ("Search".into(), "icons/search.svg".into()),
      PaneTab::Extensions => ("Extensions".into(), "icons/blocks.svg".into()),
      PaneTab::Terminal => ("Terminal".into(), "icons/terminal.svg".into()),
      PaneTab::Contributed(id) => {
        let view = self.contributed.iter().find(|view| &view.id == id)?;
        (view.title.clone(), view.icon.clone())
      }
    })
  }

  /// Every tab of the row: the ones the user added, plus the view shown now when it was reached some other way (the activity bar).
  fn visible_pane_tabs(&self) -> Vec<PaneTab> {
    let mut tabs: Vec<PaneTab> = self.pane_tabs.iter().filter(|tab| self.pane_tab_look(tab).is_some()).cloned().collect();
    let current = self.current_pane_tab();
    if !tabs.contains(&current) {
      tabs.push(current);
    }
    tabs
  }

  /// Keeps the view shown now as a tab, so that choosing another view from the plus button does not drop it.
  fn pin_pane_tab(&mut self) {
    let tabs = self.visible_pane_tabs();
    self.pane_tabs = tabs;
  }

  /// Collect folders that contain working-tree changes once for the Explorer.
  fn explorer_changed_folders(&self) -> HashSet<PathBuf> {
    let mut folders = HashSet::new();
    let Some(root) = &self.projects.active else { return folders };
    for path in self.file_status.keys() {
      for folder in path.ancestors().skip(1).take_while(|folder| folder.starts_with(root) && *folder != root.as_path()) {
        if !folders.insert(folder.to_path_buf()) {
          break;
        }
      }
    }
    folders
  }

  /// One line of the folder tree.
  pub(super) fn explorer_row(
    &self,
    row: &explorer::Row,
    changed_folders: &HashSet<PathBuf>,
    font_size: Pixels,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let path = row.path.clone();
    let selected =
      if self.explorer_selection.is_empty() { self.selected_entry.as_ref() == Some(&row.path) } else { self.explorer_selection.contains(&row.path) };
    let dim = if row.ignored && !selected { 0.55 } else { 1. };
    // A changed file takes the color of its kind, and a folder that holds changed files the color of a modified one.
    let changed = self.file_status.get(&row.path).copied();
    let mark_color = if row.is_dir {
      changed_folders.contains(&row.path).then_some(palette.modified)
    } else {
      changed.map(|kind| crate::components::kind_color(kind, &palette))
    };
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
      // Use the simple folder silhouette for both collapsed and expanded directories.
      .when(row.is_dir, |entry| entry.child(Icon::empty().path("icons/folder.svg").size_4().text_color(icon_color).opacity(dim)))
      .when(!row.is_dir, |entry| entry.child(crate::file_icons::render(&row.path, cx).opacity(dim)))
      .child(
        Label::new(row.name.clone())
          .text_size(font_size)
          .line_height(relative(1.25))
          .when_some(mark_color, |label, color| label.text_color(color))
          // Git ignored entries use a foreground token instead of a blend with the sidebar.
          .when(row.ignored, |label| label.text_color(palette.ignored))
          // Keep a changed file's status color even while it is selected.
          .when(selected && changed.is_none(), |label| label.text_color(palette.explorer_selected_text))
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
      // Use the tree guide color so folder nesting stays legible on the darker Explorer surface.
      .children((0..row.depth).map(|depth| {
        let color = if highlighted_guide == Some(depth) { palette.control_border } else { palette.explorer_guide };
        div().absolute().top_0().bottom_0().left(INDENT * depth as f32 + rems(1.)).w_px().bg(color)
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
        if modifiers.shift || modifiers.secondary(cx) {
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
  pub(super) fn render_explorer(&self, cx: &mut Context<Self>) -> AnyElement {
    // Without a project there is nothing to list: no header and no actions, the main area offers the way to choose one.
    if self.projects.active.is_none() {
      return div().size_full().into_any_element();
    }
    // Only the lines in view are built, laid out and drawn: a project can have thousands of entries.
    let marks = self.explorer_changed_folders();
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
    // Use muted outline glyphs to keep the toolbar quieter than the project name.
    let action = |id: &'static str, icon: &'static str, label: &'static str| {
      Button::new(id)
        .ghost()
        .small()
        .size_7()
        .rounded_md()
        .icon(Icon::empty().path(icon).text_color(cx.theme().muted_foreground))
        .tooltip(label)
        .accessibility_label(label)
    };
    let actions = h_flex()
      .flex_none()
      .gap_0p5()
      .items_center()
      .child(
        action("explorer-search", "icons/search.svg", "Search in files")
          .selected(self.explorer_search)
          .on_click(cx.listener(|this, _, window, cx| this.toggle_explorer_search(window, cx))),
      )
      .child(
        action("explorer-new-entry", "icons/plus.svg", "New file or folder")
          .on_click(cx.listener(|this, _, window, cx| this.new_entry_choice(window, cx))),
      )
      .child(action("explorer-refresh", "icons/rotate-cw.svg", "Refresh").on_click(cx.listener(|this, _, _, cx| {
        this.refresh_with_explorer_reveal(None, cx);
      })))
      .child(
        action("explorer-collapse", "icons/square-minus.svg", "Collapse folders").on_click(cx.listener(|this, _, _, cx| this.collapse_folders(cx))),
      );
    let header = h_flex()
      .gap_2()
      .items_center()
      // Starts at the same edge as the first tab of the row above.
      .pl_2()
      .pr_2()
      .id("explorer-header")
      .context_menu(self.explorer_menu(None, cx))
      .child(
        // The project's name is plain bold text: no icon and no filled tab around it.
        // One line box as tall as the buttons beside it, with the text centered in it, so the name and the icons share a middle line.
        div().flex_1().min_w_0().h_7().flex().items_center().px_2().child(
          div()
            .min_w_0()
            .line_height(relative(1.))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(name),
        ),
      )
      .child(actions);
    // The search icon swaps the tree for the project search with all its fields (replace, case, whole word, regular expression, the
    // files to include and to exclude); pressing it again brings the tree back.
    let below = if self.explorer_search { self.render_project_search_with(true, cx) } else { rows.into_any_element() };
    v_flex().flex_1().min_h_0().gap_2().pt_2().child(header).child(below).into_any_element()
  }

  /// The repository summary, the folder tree and the other views of the side panel.
  pub(super) fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
    // The Explorer's search field is the project search's: its controls are made, once, after this frame.
    if self.sidebar_tab == SidebarTab::Explorer && !self.search_open {
      let workspace = cx.entity();
      window.defer(cx, move |window, cx| workspace.update(cx, |this, cx| this.ensure_project_search(window, cx)));
    }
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
    // The tabs over the panel and the main area choose the view.
    // Every sidebar view uses the same surface in both appearances, distinct from its activity rail.
    let background = cx.theme().sidebar;
    v_flex()
      .size_full()
      // No border on the right: the split's handle draws the line to the main area, and a second one would double it.
      .bg(crate::theme::surface(background, cx))
      .child(v_flex().flex_1().min_h_0().child(content))
  }

  /// The simulator extension's view in the side panel, while that extension is on.
  pub(super) fn simulator_view(&self) -> Option<String> {
    let id = crate::settings::contributed_id("simulator", "simulator");
    self.contributed.iter().any(|view| view.id == id).then_some(id)
  }

  /// Shows an extension's view in the side panel.
  pub(super) fn open_contributed(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    self.sidebar_visible = true;
    self.sidebar_tab = SidebarTab::Contributed;
    self.contributed_tab = Some(id);
    self.hovered_folder = None;
    self.sync_contributed(cx);
    // The view of the sidebar and the editor come back when the terminals or the AI view were taking the main area.
    if self.full_area_open() {
      self.hide_terminal(window, cx);
    }
    cx.notify();
  }

  /// Puts the files in the side panel.
  pub(super) fn show_files_pane(&mut self, _: &crate::ShowFilesPane, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    self.pin_pane_tab();
    self.select_sidebar_tab(SidebarTab::Explorer, window, cx);
    self.pin_pane_tab();
  }

  /// Puts the changes in the side panel.
  pub(super) fn show_changes_pane(&mut self, _: &crate::ShowChangesPane, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    self.pin_pane_tab();
    self.select_sidebar_tab(SidebarTab::Git, window, cx);
    self.pin_pane_tab();
  }

  /// Adds the project's terminals to the tab row and shows them under it.
  pub(super) fn show_terminal_pane(&mut self, _: &crate::ShowTerminalPane, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info("Open a project to show its terminal."), cx);
      return;
    }
    // In a conversation the terminal opens under it, in the drawer, and the conversation stays on screen.
    if let Some(chat) = self.shown_chat.clone() {
      chat.update(cx, |chat, cx| {
        chat.terminal_open = true;
        cx.emit(crate::chat::ChatEvent::TerminalToggled);
        cx.notify();
      });
      return;
    }
    // The view shown now stays as a tab next to the terminal.
    self.pin_pane_tab();
    self.open_terminal_tab(window, cx);
    self.pin_pane_tab();
  }

  /// Shows the terminals as a tab of the row: they take the area under it, and the row stays.
  fn open_terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.show_terminal(window, cx);
    self.terminal_pane_tab = true;
    // The terminals are the tab on screen; a device that was open stays as its own tab beside them.
    self.second_device_active = false;
    cx.notify();
  }

  /// Puts the simulator in the side panel.
  pub(super) fn show_simulator_pane(&mut self, _: &crate::ShowSimulatorPane, window: &mut Window, cx: &mut Context<Self>) {
    match self.simulator_view() {
      Some(id) => {
        // The first time, the devices are set up in a dialog; Done comes back here.
        if !self.settings.read(cx).preferences.devices_ready {
          self.open_device_setup(window, cx);
          return;
        }
        // With two editors shown the devices take the second one's place, as the terminals do; otherwise they are in the side panel.
        // The devices open in the second editor group, or in the panel of an open conversation.
        if self.open_device_pane(id.clone(), cx) {
          return;
        }
        // With one editor, the second group is made first, so the devices always open beside the code.
        self.toggle_editor_split(&crate::ToggleEditorSplit, window, cx);
        self.open_device_pane(id, cx);
      }
      None => window.push_notification(Notification::info("Turn on the Simulator extension first."), cx),
    }
  }

  /// Toggles the panel of files and changes while preserving its view and width.
  pub(super) fn toggle_side_panel(&mut self, _: &ToggleSidePanel, window: &mut Window, cx: &mut Context<Self>) {
    if self.full_area_open() {
      return;
    }
    self.sidebar_visible = !self.sidebar_visible;
    // Move focus out of the hidden sidebar so workspace shortcuts remain available.
    if !self.sidebar_visible {
      self.focus_handle.focus(window, cx);
    }
    self.remember_layout(cx);
    cx.notify();
  }

  /// Show a view of the sidebar: Explorer reveals the open file, and the editor and the sidebar come back
  /// when the terminals or the AI view were taking the main area.
  pub(super) fn select_sidebar_tab(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
    let entering_explorer = tab == SidebarTab::Explorer && self.sidebar_tab != tab;
    // Selecting a view from the rail also reveals a collapsed sidebar.
    self.sidebar_visible = true;
    self.remember_layout(cx);
    self.sidebar_tab = tab;
    self.hovered_folder = None;
    if tab == SidebarTab::Git {
      self.ensure_graph(cx);
      self.line_counts_read = None;
      self.refresh_line_counts(cx);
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

  /// Lay out the pages of the rail: terminals, Extensions, its contributed shortcuts, and project settings.
  pub(super) fn render_activity_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let sidebar_shown = self.sidebar_visible && !self.full_area_open();
    // Center each compact button in a full-width row.
    let cell = || h_flex().relative().w_full().h_10().flex_none().items_center().justify_center();
    // Anchor the status dot to the square button so its position follows the button's edges.
    let button_frame = || div().relative().size_9().flex_none();
    let mut buttons: HashMap<String, AnyElement> = HashMap::new();
    // Each button an extension adds, while the extension is switched on.
    for contributed in &self.contributed {
      // The simulator is reached from the plus button of the pane, not from the rail.
      if self.simulator_view().as_ref() == Some(&contributed.id) {
        continue;
      }
      let (workspace, id) = (workspace.clone(), contributed.id.clone());
      let chosen = self.sidebar_tab == SidebarTab::Contributed && self.contributed_tab.as_ref() == Some(&contributed.id) && sidebar_shown;
      let button = activity_tab(
        SharedString::from(format!("extension-{}", contributed.id)),
        Icon::empty().path(contributed.icon.clone()),
        contributed.title.clone(),
        chosen,
        &palette,
        move |_, window, cx| {
          let id = id.clone();
          workspace.update(cx, |this, cx| this.open_contributed(id, window, cx))
        },
      );
      // A view whose script reports a number (the open issues) shows it in the same blue pill.
      let badge = contributed.view.read(cx).badge().filter(|count| *count > 0).map(|count| activity_corner_count(count, cx));
      buttons.insert(contributed.id.clone(), cell().child(button_frame().child(button).children(badge)).into_any_element());
    }
    let layout = self.settings.read(cx).preferences.activity_bar.clone();
    let ids = extension_activity_ids(cx);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    // Surface running commands on the rail even when the terminal is hidden or docked below the editor.
    let terminal_active =
      [self.projects.active.clone(), std::env::home_dir()].iter().flatten().any(|root| self.project_has_terminal_activity(root, cx));
    let terminal_focus = self.focus_handle.clone();
    let terminal_selected = self.system_terminal && !self.activity_open;
    let terminal = button_frame()
      // The same kind of button as the rest of the rail, so its tooltip appears where theirs do.
      .child(activity_tab(
        "terminal-full-toggle",
        Icon::empty().path("icons/terminal.svg"),
        if terminal_active { "Terminal — command running" } else { "Terminal" },
        terminal_selected,
        &palette,
        move |_, window, cx| terminal_focus.dispatch_action(&ToggleFullTerminal, window, cx),
      ))
      .when(terminal_active, |cell| {
        // Pulse the orange corner dot when a terminal command starts.
        let dot = activity_corner_dot(palette.activity_accent, cx).with_animation(
          ("terminal-pulse", self.terminal_pulse),
          Animation::new(TERMINAL_PULSE),
          |dot, delta| dot.opacity(1. - 0.7 * (delta * std::f32::consts::PI).sin()),
        );
        cell.child(dot)
      });
    // The Extensions button starts the group of secondary tools.
    let extensions = cell().child(activity_tab(
      "extensions-toggle",
      SidebarTab::Extensions.icon(),
      SidebarTab::Extensions.label(),
      self.sidebar_tab == SidebarTab::Extensions && sidebar_shown,
      &palette,
      move |_, window, cx| workspace.update(cx, |this, cx| this.select_sidebar_tab(SidebarTab::Extensions, window, cx)),
    ));
    // Git carries the number of changed files; Code only shows a blue dot that says something changed, as the Explorer did.
    let changed = self.git.as_ref().map_or(0, ws_git::Summary::changed);
    let frame = || div().relative().size_9().flex_none();
    // The way back to the files and the editor from the pages that take the whole window.
    let code = cell().child(
      frame()
        .child(rail_tab(
          "code-view",
          Icon::empty().path("icons/layout-grid.svg"),
          "Code",
          !self.full_area_open() && !matches!(self.sidebar_tab, SidebarTab::Extensions | SidebarTab::Git | SidebarTab::Contributed),
          true,
          &palette,
          {
            let workspace = cx.entity();
            move |_, window, cx| workspace.update(cx, |this, cx| this.show_code(window, cx))
          },
        ))
        .children((changed > 0).then(|| activity_corner_dot(cx.theme().primary, cx).top_neg_0p5().right_neg_0p5())),
    );
    // The changes of the repository, under Code: the Git view of the side panel.
    let git = cell().child(
      frame()
        .child(rail_tab(
          "git-view",
          Icon::empty().path("icons/git-branch.svg"),
          "Git",
          !self.full_area_open() && self.sidebar_tab == SidebarTab::Git,
          true,
          &palette,
          |_, window, cx| window.dispatch_action(Box::new(crate::ShowChangesPane), cx),
        ))
        .children((changed > 0).then(|| activity_corner_count(changed, cx).top_neg_1().right_neg_1())),
    );
    // The full-width rows keep the buttons centered and aligned along the rail.
    v_flex()
      .flex_none()
      .items_center()
      .w_full()
      // Together with the first row's inset, this matches the space beside its button.
      .pt_2()
      // What runs in every project: fixed at the top of the rail.
      .child(cell().child(self.render_sessions_button(cx)))
      .child(code)
      .child(git)
      .child(cell().child(terminal))
      // Terminals are apart from the pages that follow.
      .child(gpui_kit::component::separator::Separator::horizontal().w_5().h_px().my_1().flex_none().color(palette.border))
      .child(extensions)
      .children(layout.visible(&ids).into_iter().filter_map(|id| buttons.remove(id)))
  }

  /// Shows the Explorer beside the editor. Terminals that fill the window give way; docked ones stay.
  pub(super) fn show_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.terminal_visible() && self.shown_terminal_place() == TerminalPlace::Full {
      self.hide_terminal(window, cx);
    } else {
      self.leave_settings();
      self.focus_handle.focus(window, cx);
    }
    self.sidebar_visible = true;
    self.sidebar_tab = SidebarTab::Explorer;
    cx.notify();
  }

  /// The terminals, filling the main area like a terminal window: a tab strip when there are several tabs, and the panes of the
  /// shown tab, split side by side or one above the other, each with a small header.
  pub(super) fn render_terminal_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (Some(root), Some(arrangement)) = (self.terminal_root(), self.arrangement()) else {
      return Label::new("No terminal is open.").text_color(theme.muted_foreground).p_3().into_any_element();
    };
    let Some(node) = arrangement.current().cloned() else {
      return Label::new("No terminal is open.").text_color(theme.muted_foreground).p_3().into_any_element();
    };
    // The computer's own terminal has the list of its shells at the left, like the list of threads, instead of a strip of tabs.
    let listed = self.system_terminal;
    let strip = (arrangement.tabs.len() > 1 && !listed).then(|| {
      let tabs = arrangement.tabs.iter().enumerate().map(|(index, tab)| {
        let first = tab.panes().first().cloned();
        let label = first.as_ref().map(|terminal| terminal.read(cx).title()).unwrap_or_default();
        let key = first.map_or_else(|| index.to_string(), |terminal| terminal.entity_id().to_string());
        let owner = cx.weak_entity();
        let close = tab_close(
          SharedString::from(format!("close-terminal-tab-{key}")),
          false,
          index == arrangement.active,
          move |_, window, cx| {
            let _ = owner.update(cx, |this, cx| this.close_terminal_tab(index, window, cx));
          },
          cx,
        );
        strip_tab(SharedString::from(format!("terminal-tab-{key}")), label, index == arrangement.active, close, cx)
          .on_click(cx.listener(move |this, _, window, cx| this.select_terminal_tab(index, window, cx)))
      });
      strip(cx).child(h_flex().flex_1().min_w_0().h_full().gap_1().items_center().children(tabs)).child(
        Button::new("terminal-new-tab")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/plus.svg").size_4())
          .tooltip("New terminal tab")
          .mx_2()
          .on_click(cx.listener(|this, _, window, cx| this.new_terminal(&NewTerminal, window, cx))),
      )
    });
    // Every pane carries its tools (split, new, close, hide), also in the computer's terminal.
    let headers = true;
    let history = listed.then(|| self.render_terminal_history(arrangement, cx));
    let content = v_flex()
      .size_full()
      // The grip that drags the panel exists only while the experiment is on.
      .when(!self.system_terminal && self.settings.read(cx).preferences.experiment_enabled(ws_storage::Experiment::TerminalDragDock), |panel| {
        panel.child(self.terminal_grip(cx))
      })
      .children(strip)
      .child(div().flex_1().min_h_0().child(self.render_pane_node(&node, headers, node.panes().len() == 1, &root.to_string_lossy(), cx)));
    match history {
      Some(history) => {
        // The list can be dragged wider or narrower, at the width of the column of threads.
        let settings = self.settings.clone();
        h_resizable("terminal-history-split")
          .on_resize(move |state, _, cx| {
            let Some(width) = state.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
            if settings.read(cx).preferences.sidebar_width != Some(width) {
              settings.update(cx, |model, cx| {
                model.preferences.sidebar_width = Some(width);
                cx.notify();
              });
            }
          })
          .child(
            resizable_panel()
              .size(crate::settings::sidebar_width(&self.settings, cx))
              .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
              .fixed()
              .child(history),
          )
          .child(resizable_panel().child(div().size_full().min_w_0().child(content)))
          .into_any_element()
      }
      None => content.into_any_element(),
    }
  }

  /// The list of the shells at the left of the computer's terminal: one card for each, the shown one filled, and a button for a new one.
  fn render_terminal_history(&self, arrangement: &Arrangement<Entity<Terminal>>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let hover = crate::theme::raised(palette.hover, cx);
    let cards = arrangement.tabs.iter().enumerate().map(|(index, tab)| {
      let first = tab.panes().first().cloned();
      let title = first.as_ref().map(|terminal| terminal.read(cx).title()).unwrap_or_default();
      // The folder the shell is in (home shown as a tilde) and whether a program holds it.
      let home = dirs_home();
      let subtitle: SharedString = first
        .as_ref()
        .and_then(|terminal| terminal.read(cx).directory())
        .map(|dir| {
          if Some(&dir) == home.as_ref() {
            "~".to_string()
          } else {
            dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string())
          }
        })
        .unwrap_or_else(|| "Shell".to_string())
        .into();
      let busy = first.as_ref().is_some_and(|terminal| terminal.read(cx).has_foreground_job());
      let key = first.map_or_else(|| index.to_string(), |terminal| terminal.entity_id().to_string());
      let shown = index == arrangement.active;
      let owner = cx.weak_entity();
      let close = tab_close(
        SharedString::from(format!("close-terminal-tab-{key}")),
        false,
        shown,
        move |_, window, cx| {
          let _ = owner.update(cx, |this, cx| this.close_terminal_tab(index, window, cx));
        },
        cx,
      );
      // The same card as a thread in the column of the activity views.
      h_flex()
        .id(SharedString::from(format!("terminal-card-{key}")))
        .group("strip-tab")
        .w_full()
        .px_2()
        .py_1()
        .gap_1p5()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(palette.border)
        .cursor_pointer()
        .when(shown, |card| card.bg(hover))
        .hover(|card| card.bg(hover))
        .child(Icon::empty().path("icons/terminal.svg").size_4().text_color(muted).flex_none())
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
            // Where the shell is, and what it is busy with, so the cards of several shells tell apart.
            .child(div().truncate().text_xs().text_color(muted).child(subtitle)),
        )
        .children(busy.then(|| div().size_2().flex_none().rounded_full().bg(cx.theme().success)))
        .child(close)
        .on_click(cx.listener(move |this, _, window, cx| this.select_terminal_tab(index, window, cx)))
    });
    v_flex()
      .relative()
      .flex_none()
      .size_full()
      .gap_2()
      .p_2()
      .child(
        h_flex().h_8().items_center().justify_between().px_1().child(Label::new("Terminals").font_weight(FontWeight::SEMIBOLD)).child(
          Button::new("terminal-new-tab")
            .ghost()
            .small()
            .icon(Icon::empty().path("icons/plus.svg").size_4())
            .tooltip("New terminal")
            .on_click(cx.listener(|this, _, window, cx| this.new_terminal(&NewTerminal, window, cx))),
        ),
      )
      .child(v_flex().id("terminal-cards").flex_1().min_h_0().overflow_y_scroll().gap_2().children(cards))
      .child(self.edge_probe(cx))
      .into_any_element()
  }

  /// A part of a tab: a pane, or two parts split by a divider that can be dragged.
  pub(super) fn render_pane_node(
    &self,
    node: &Node<Entity<Terminal>>,
    headers: bool,
    can_hide: bool,
    key: &str,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    match node {
      Node::Pane(terminal) => self.render_pane(terminal, headers, can_hide, cx),
      Node::Split { id, direction, first, second } => {
        let id = SharedString::from(format!("terminal-split-{key}-{id}"));
        let group = match direction {
          Direction::Columns => h_resizable(id),
          Direction::Rows => v_resizable(id),
        };
        group
          // Each part fills the height it is given, so that a split never shrinks to the height of its text.
          .child(resizable_panel().child(div().size_full().min_h_0().min_w_0().child(self.render_pane_node(first, headers, can_hide, key, cx))))
          .child(resizable_panel().child(div().size_full().min_h_0().min_w_0().child(self.render_pane_node(second, headers, can_hide, key, cx))))
          .into_any_element()
      }
    }
  }

  /// The tools of a shell as a small group over its top right corner, in place of a row of its own: split it either way, open a new
  /// terminal, close this one (after asking) and hide the terminals. The shell keeps the whole area.
  fn pane_toolbar(&self, terminal: &Entity<Terminal>, can_hide: bool, cx: &mut Context<Self>) -> Div {
    let theme = cx.theme().clone();
    let workspace = cx.entity();
    let id = terminal.entity_id();
    // One round-cornered button of the group; the click handler gets the window's workspace and this shell.
    let tool = |name: &'static str, icon: &'static str, tooltip: &'static str| {
      Button::new(SharedString::from(format!("terminal-{name}-{id}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path(icon).size_4())
        .tooltip(tooltip)
        .accessibility_label(tooltip)
    };
    let divider = || div().w_px().h_4().flex_none().bg(theme.border);
    let (split_columns, split_rows, new, close, hide) =
      (workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone());
    let (columns_terminal, rows_terminal, close_terminal) = (terminal.clone(), terminal.clone(), terminal.clone());
    h_flex()
      .absolute()
      .top_1()
      .right_2()
      .items_center()
      .gap_0p5()
      .p_0p5()
      .rounded_lg()
      .border_1()
      .border_color(theme.border)
      .bg(theme.popover)
      // The group sits over the shell's text: a click on it must not reach the shell, nor the title band under it, where a quick
      // second click would zoom the window.
      .occlude()
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .child(tool("split-columns", "icons/square-split-horizontal.svg", "Split Terminal Horizontally (⌘D)").on_click(move |_, window, cx| {
        split_columns.update(cx, |this, cx| this.split_pane(columns_terminal.clone(), Direction::Columns, window, cx))
      }))
      .child(divider())
      .child(
        tool("split-rows", "icons/square-split-vertical.svg", "Split Terminal Vertically (⇧⌘D)")
          .on_click(move |_, window, cx| split_rows.update(cx, |this, cx| this.split_pane(rows_terminal.clone(), Direction::Rows, window, cx))),
      )
      .child(divider())
      // The plus opens a new terminal as a tab of its own.
      .child(
        tool("new", "icons/plus.svg", "New Terminal (⌘T)")
          .on_click(move |_, window, cx| new.update(cx, |this, cx| this.new_terminal(&NewTerminal, window, cx))),
      )
      .child(divider())
      .child(
        tool("close", "icons/trash.svg", "Close Terminal")
          .on_click(move |_, window, cx| close.update(cx, |this, cx| this.confirm_close_pane(close_terminal.clone(), window, cx))),
      )
      // Hiding takes every shell of the dock away, so the button is only on a lone shell; with several, the trash closes just one.
      .when(can_hide, |group| {
        group.child(divider()).child(
          tool("hide", "icons/x.svg", "Hide Terminal (⌘J)").on_click(move |_, window, cx| hide.update(cx, |this, cx| this.hide_terminal(window, cx))),
        )
      })
  }

  /// Asks before closing a shell: it stops the running process and clears the shell's history.
  fn confirm_close_pane(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    let title = terminal.read(cx).title();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, terminal) = (workspace.clone(), terminal.clone());
      alert
        .centered_modal()
        .title(format!("Close terminal \"{title}\"?"))
        .description("This stops the running process and clears its history.")
        .width(px(430.))
        .confirm()
        .ok_text("Confirm")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          workspace.update(cx, |this, cx| this.close_pane(terminal.clone(), window, cx));
          true
        })
    });
  }

  /// One shell; with `tools` set, the group of its tools floats over its top right corner.
  pub(super) fn render_pane(&self, terminal: &Entity<Terminal>, tools: bool, can_hide: bool, cx: &mut Context<Self>) -> AnyElement {
    let toolbar = tools.then(|| self.pane_toolbar(terminal, can_hide, cx));
    div().relative().size_full().child(div().size_full().child(terminal.clone())).children(toolbar).into_any_element()
  }
}

impl Workspace {
  /// The small warning beside Settings while an account has a permission problem; a click opens Accounts. `None` when nothing needs
  /// attention.
  pub(super) fn account_badge(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
    let theme = cx.theme().clone();
    self.settings.read(cx).accounts.items.iter().any(|account| account.issue.is_some()).then(|| {
      div()
        .id("account-attention")
        .size_4()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .bg(theme.warning)
        .text_color(theme.warning_foreground)
        .child(Icon::new(IconName::TriangleAlert).size_3())
        .tooltip(|window, cx| Tooltip::new("An account needs attention").build(window, cx))
        .on_click(cx.listener(|this, _, window, cx| this.open_settings_page("Git accounts", window, cx)))
    })
  }
}

/// What the menu of the plus button needs to know: which view is shown and whether the simulator is there.
#[derive(Clone)]
pub(super) struct PaneMenu {
  pub simulating: bool,
  pub has_simulator: bool,
  /// The commands of the menu are run from here, so they reach the window whichever editor group the button is in.
  pub focus: FocusHandle,
}

/// The plus button that opens a view in the pane, with the menu of views; the row of the pane and the second editor group share it.
pub(super) fn pane_add_button(id: &'static str, menu: PaneMenu) -> impl IntoElement {
  let PaneMenu { simulating, has_simulator, focus, .. } = menu;
  Button::new(id)
    .ghost()
    .small()
    .size_7()
    .rounded_md()
    .icon(IconName::Plus)
    .tooltip("Open in this pane")
    .accessibility_label("Open in this pane")
    .dropdown_menu(move |menu, _, _| {
      let entry = |label: &'static str, icon: &'static str, shown: bool, action: Box<dyn Action>| {
        PopupMenuItem::new(label).icon(Icon::empty().path(icon)).checked(shown).action(action)
      };
      let menu = menu.action_context(focus.clone()).check_side(gpui_kit::component::Side::Right).item(entry(
        "Terminal",
        "icons/terminal.svg",
        false,
        Box::new(crate::ShowTerminalPane),
      ));
      // The simulator comes with an extension, which can be switched off.
      if has_simulator {
        menu.item(entry("Device", "icons/smartphone.svg", simulating, Box::new(crate::ShowSimulatorPane)))
      } else {
        menu
      }
    })
}
