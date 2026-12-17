//! Explorer, sidebar, activity bar, terminals and AI agent panes.

use super::*;

impl Workspace {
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
  pub(super) fn render_explorer(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
      Button::new(id).ghost().small().icon(Icon::empty().path(icon).text_color(cx.theme().muted_foreground)).tooltip(label).accessibility_label(label)
    };
    let actions = h_flex()
      .flex_none()
      .gap_0p5()
      .items_center()
      .child(
        action("explorer-new-file", "icons/file-plus-corner.svg", "New file")
          .on_click(cx.listener(|this, _, window, cx| this.new_entry(false, window, cx))),
      )
      .child(
        action("explorer-new-folder", "icons/folder-plus.svg", "New folder")
          .on_click(cx.listener(|this, _, window, cx| this.new_entry(true, window, cx))),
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
      .pl_5()
      .pr_2()
      .id("explorer-header")
      .context_menu(self.explorer_menu(None, cx))
      .child(Label::new(name).flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().overflow_hidden().text_ellipsis())
      .child(actions);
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
    // The row that chooses the view is in the title band, so the sidebar runs from the title band down to the window's bottom edge.
    // Every sidebar view uses the same surface in both appearances, distinct from its activity rail.
    let background = cx.theme().sidebar;
    v_flex()
      .size_full()
      .bg(background)
      .child(v_flex().flex_1().min_h_0().when(self.sidebar_tab == SidebarTab::Explorer, |sidebar| sidebar.pt_3()).child(content))
  }

  /// Toggles the sidebar while preserving the view and its width.
  pub(super) fn toggle_sidebar(&mut self, _: &ToggleSidebar, window: &mut Window, cx: &mut Context<Self>) {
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

  /// Lay out main navigation, followed by Extensions, its contributed shortcuts, and project settings.
  pub(super) fn render_activity_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let changed = self.git.as_ref().map_or(0, Summary::changed);
    let sidebar_shown = self.sidebar_visible && !self.full_area_open();
    // Center each compact button in a full-width row.
    let cell = || h_flex().relative().w_full().h_10().flex_none().items_center().justify_center();
    // Anchor the status dot to the square button so its position follows the button's edges.
    let button_frame = || div().relative().size_9().flex_none();
    let mut buttons: HashMap<String, AnyElement> = SidebarTab::ALL
      .into_iter()
      // Extensions sits between main navigation and its contributed shortcuts.
      .filter(|tab| *tab != SidebarTab::Extensions)
      .map(|tab| {
        let workspace = workspace.clone();
        let focus = self.focus_handle.clone();
        let button = activity_tab(tab.label(), tab.icon(), tab.label(), tab == self.sidebar_tab && sidebar_shown, &palette, move |_, window, cx| {
          if tab == SidebarTab::Search {
            focus.dispatch_action(&SearchProject, window, cx);
            return;
          }
          workspace.update(cx, |this, cx| this.select_sidebar_tab(tab, window, cx))
        });
        // Git carries the number of changed files; the Explorer only shows a blue dot that says something changed.
        let badge = (changed > 0)
          .then(|| match tab {
            SidebarTab::Git => Some(activity_corner_count(changed, cx)),
            SidebarTab::Explorer => Some(activity_corner_dot(cx.theme().primary, cx)),
            _ => None,
          })
          .flatten();
        (tab.id().to_string(), cell().child(button_frame().child(button).children(badge)).into_any_element())
      })
      .collect();
    // Each button an extension adds, while the extension is switched on.
    for contributed in &self.contributed {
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
          workspace.update(cx, |this, cx| {
            this.sidebar_visible = true;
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
      // A view whose script reports a number (the open issues) shows it in the same blue pill.
      let badge = contributed.view.read(cx).badge().filter(|count| *count > 0).map(|count| activity_corner_count(count, cx));
      buttons.insert(contributed.id.clone(), cell().child(button_frame().child(button).children(badge)).into_any_element());
    }
    let layout = self.settings.read(cx).preferences.activity_bar.clone();
    let ids = extension_activity_ids(cx);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    // Surface running commands on the rail even when the terminal is hidden or docked below the editor.
    let terminal_active = self.projects.active.as_ref().is_some_and(|root| self.project_has_terminal_activity(root, cx));
    let terminal_focus = self.focus_handle.clone();
    let terminal_selected =
      self.terminal_open && self.terminal_place == TerminalPlace::Full && self.project_settings.is_none() && self.app_settings.is_none();
    let terminal = button_frame()
      .child(
        Button::new("terminal-full-toggle")
          .custom(
            ButtonCustomVariant::new(cx)
              .color(gpui_kit::transparent_black())
              .foreground(if terminal_selected { palette.text } else { palette.rail_text })
              .hover(palette.hover)
              .active(palette.explorer_selected),
          )
          .selected(terminal_selected)
          .size_9()
          .p_0()
          .rounded_md()
          .child(Icon::empty().path("icons/terminal.svg").size_5())
          .accessibility_label("Terminal")
          .tooltip(if terminal_active { "Terminal — command running" } else { "Terminal" })
          .on_click(move |_, window, cx| terminal_focus.dispatch_action(&ToggleFullTerminal, window, cx)),
      )
      .when(terminal_active, |cell| {
        // Pulse the orange corner dot when a terminal command starts.
        let dot = activity_corner_dot(palette.activity_accent, cx).with_animation(
          ("terminal-pulse", self.terminal_pulse),
          Animation::new(TERMINAL_PULSE),
          |dot, delta| dot.opacity(1. - 0.7 * (delta * std::f32::consts::PI).sin()),
        );
        cell.child(dot)
      });
    // Project settings sits below the extension shortcuts; its badge indicates when something needs attention.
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
    // The Extensions button starts the group of secondary tools.
    let extensions = cell().child(activity_tab(
      "extensions-toggle",
      SidebarTab::Extensions.icon(),
      SidebarTab::Extensions.label(),
      self.sidebar_tab == SidebarTab::Extensions && sidebar_shown,
      &palette,
      move |_, window, cx| workspace.update(cx, |this, cx| this.select_sidebar_tab(SidebarTab::Extensions, window, cx)),
    ));
    // The full-width rows keep the buttons centered and aligned along the rail.
    v_flex()
      .flex_none()
      .items_center()
      .w_full()
      // Together with the first row's inset, this matches the space beside its button.
      .pt_2()
      .children(
        PRIMARY_ACTIVITY_ITEMS.into_iter().filter(|(id, _)| !layout.is_hidden(id)).filter_map(|(id, _)| buttons.remove(id)).collect::<Vec<_>>(),
      )
      .child(cell().child(terminal))
      // Match the title band's divider to mark the end of the primary navigation group.
      .child(gpui_kit::component::separator::Separator::horizontal().w_5().h_px().my_1().flex_none().color(palette.border))
      .child(extensions)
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
  /// shown tab, split side by side or one above the other, each with a small header.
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
    // Every pane has its header (close, title, menu), also when it is the only one.
    let headers = true;
    v_flex()
      .size_full()
      // The grip that drags the panel exists only while the experiment is on.
      .when(self.settings.read(cx).preferences.experiment_enabled(ws_storage::Experiment::TerminalDragDock), |panel| {
        panel.child(self.terminal_grip(cx))
      })
      .children(strip)
      .child(div().flex_1().min_h_0().child(self.render_pane_node(&node, headers, &root.to_string_lossy(), cx)))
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

  /// One shell, with a header (close, title, menu) when `headers` is set.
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
            // The menu grows to the left from the button's right edge, so it stays inside the window at the panel's top right.
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
              let (tab, vertical, horizontal, restart, close) =
                (menu_workspace.clone(), menu_workspace.clone(), menu_workspace.clone(), menu_workspace.clone(), menu_workspace.clone());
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
