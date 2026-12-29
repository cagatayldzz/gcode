//! Explorer, sidebar, activity bar, terminals and AI agent panes.

use super::*;
use crate::components::KeyboardStop as _;
use crate::menu::{MenuButton as _, MenuOnRightClick as _};
use crate::strings::{tr, trf};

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
      PaneTab::Files => (tr("commonFiles2").into(), "icons/copy.svg".into()),
      PaneTab::Changes => (tr("commonChanges").into(), "icons/git-compare.svg".into()),
      PaneTab::Search => (tr("commonSearch").into(), "icons/search.svg".into()),
      PaneTab::Extensions => (tr("commonExtensions").into(), "icons/blocks.svg".into()),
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
  pub(super) fn explorer_changed_folders(&self) -> HashSet<PathBuf> {
    let mut folders = HashSet::new();
    let roots = self.window_roots();
    for path in self.file_status.keys() {
      let Some(root) = roots.iter().find(|root| path.starts_with(root)) else { continue };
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
    // A folder's heading is open unless it was closed.
    let open = self.expanded.contains(&row.path) != row.root;
    let status = row.root.then(|| self.folder_status(&row.path)).flatten();
    let menu = self.explorer_menu(Some(row), cx);
    let highlighted_guide = self
      .hovered_folder
      .as_ref()
      .and_then(|(folder, depth)| (row.depth > *depth && row.path.starts_with(folder) && self.expanded.contains(folder)).then_some(*depth));
    h_flex()
      .id(SharedString::from(format!("entry-{}", row.path.display())))
      .keyboard_row(cx)
      .aria_label(row.name.clone())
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
          .when(row.root, |label| label.font_weight(FontWeight::SEMIBOLD))
          .text_ellipsis(),
      )
      .when_some(status, |entry, status| entry.child(Label::new(status).min_w_0().text_xs().text_color(palette.text_secondary).truncate()))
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
      .native_context_menu(menu, cx)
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
        action("explorer-search", "icons/search.svg", tr("panelsSearchFiles"))
          .selected(self.explorer_search)
          .on_click(cx.listener(|this, _, window, cx| this.toggle_explorer_search(window, cx))),
      )
      .child(
        action("explorer-new-entry", "icons/plus.svg", tr("panelsNewFileOrFolder"))
          .on_click(cx.listener(|this, _, window, cx| this.new_entry_choice(window, cx))),
      )
      .child(crate::components::SpinButton::new(
        "explorer-refresh-turns",
        Button::new("explorer-refresh").ghost().small().size_7().rounded_md().tooltip(tr("commonRefresh")).accessibility_label(tr("commonRefresh")),
        cx.theme().muted_foreground,
        cx.listener(|this, _, _, cx| this.refresh_with_explorer_reveal(None, cx)),
      ))
      .child(
        action("explorer-collapse", "icons/square-minus.svg", tr("panelsCollapseFolders"))
          .on_click(cx.listener(|this, _, _, cx| this.collapse_folders(cx))),
      );
    let header = h_flex()
      .gap_2()
      .items_center()
      // Starts at the same edge as the first tab of the row above.
      .pl_2()
      .pr_2()
      .id("explorer-header")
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
      .child(actions)
      .native_context_menu(self.explorer_menu(None, cx), cx);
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
        None => Label::new(tr("commonExtensionNot")).text_color(cx.theme().muted_foreground).p_3().into_any_element(),
      },
      SidebarTab::Git => match self.render_git(window, cx) {
        Some(git) => git.into_any_element(),
        None => Label::new(tr("commonNotGitRepository")).text_color(cx.theme().muted_foreground).p_3().into_any_element(),
      },
    };
    // The tabs over the panel and the main area choose the view.
    // Every sidebar view has the fill of the rail beside it in both appearances, as the thread column and the pages' lists do.
    let background = colors(cx).rail;
    v_flex()
      .size_full()
      // No border on the right: the split's handle draws the line to the main area, and a second one would double it.
      .bg(crate::theme::surface(background, cx))
      .child(v_flex().flex_1().min_h_0().child(content))
      // Under every view, as under the thread column, so the player does not come and go with the chosen view.
      .children(crate::spotify::mini_player(&self.spotify, &self.settings, cx))
  }

  /// The simulator extension's view in the side panel, while that extension is on.
  pub(super) fn simulator_view(&self) -> Option<String> {
    let id = crate::settings::contributed_id("simulator", "simulator");
    self.contributed.iter().any(|view| view.id == id).then_some(id)
  }

  /// Shows an extension's view in the side panel.
  pub(super) fn open_contributed(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    // The view is drawn where Settings, a page or a conversation are, so all of them give way first. Left to `hide_terminal`, an
    // open terminal drawer would be all that the first click closed.
    self.leave_settings();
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

  /// Opens the Git tab on its history, where the commits that are not pushed yet are listed first and the push button is over them.
  pub(super) fn show_unpushed_commits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.show_changes_pane(&crate::ShowChangesPane, window, cx);
    self.set_git_view(GitView::Graph, cx);
  }

  /// Adds the project's terminals to the tab row and shows them under it.
  pub(super) fn show_terminal_pane(&mut self, _: &crate::ShowTerminalPane, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      window.push_notification(Notification::info(tr("commonOpenProjectShow")), cx);
      return;
    }
    // In a conversation the terminal opens under it, in the drawer, and the conversation stays on screen.
    // A new conversation has the same drawer.
    if self.shown_chat.is_some() || self.composer.is_some() {
      self.show_drawer_terminal(window, cx);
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
    self.split_browser = None;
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
      None => window.push_notification(Notification::info(tr("panelsTurnSimulator")), cx),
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
    // The view is drawn where Settings, a page or a conversation are, so all of them give way first. Left to `hide_terminal`, an
    // open terminal drawer would be all that the first click closed.
    self.leave_settings();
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
    // Anchor badges to the square button so their position follows the button's edges.
    let button_frame = || div().relative().size_9().flex_none();
    let mut buttons: Vec<AnyElement> = Vec::new();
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
      buttons.push(cell().child(button_frame().child(button).children(badge)).into_any_element());
    }
    // Spotify shows a card at the foot of the side column instead of a view of its own.
    if crate::extensions::is_active(crate::spotify::EXTENSION, cx) {
      buttons.push(cell().child(self.render_spotify_button(cx)).into_any_element());
    }
    // The tooltip says that a command runs, even when the terminal is hidden or docked below the editor.
    let terminal_active =
      [self.projects.active.clone(), std::env::home_dir()].iter().flatten().any(|root| self.project_has_terminal_activity(root, cx));
    let terminal_focus = self.focus_handle.clone();
    let terminal_selected = self.system_terminal && !self.full_terminal_covered();
    // The same kind of button as the rest of the rail, so its tooltip appears where theirs do.
    let terminal = button_frame().child(activity_tab(
      "terminal-full-toggle",
      Icon::empty().path("icons/terminal.svg"),
      if terminal_active { tr("panelsTerminalCommand") } else { "Terminal" },
      terminal_selected,
      &palette,
      move |_, window, cx| terminal_focus.dispatch_action(&ShowFullTerminal, window, cx),
    ));
    // The Extensions button starts the group of secondary tools.
    let extensions = cell().child(activity_tab(
      "extensions-toggle",
      SidebarTab::Extensions.icon(),
      SidebarTab::Extensions.label(),
      self.sidebar_tab == SidebarTab::Extensions && sidebar_shown,
      &palette,
      move |_, window, cx| workspace.update(cx, |this, cx| this.select_sidebar_tab(SidebarTab::Extensions, window, cx)),
    ));
    // Git's command starts at the window's own focus handle, like the terminal's, so it arrives wherever the keyboard is.
    let git_focus = self.focus_handle.clone();
    // Git carries the number of changed files; Code only shows a blue dot that says something changed, as the Explorer did.
    let changed = self.git.as_ref().map_or(0, ws_git::Summary::changed);
    let frame = || div().relative().size_9().flex_none();
    // The way back to the files and the editor from the pages that take the whole window.
    let code = cell().child(
      frame()
        .child(rail_tab(
          "code-view",
          Icon::empty().path("icons/layout-grid.svg"),
          tr("commonCode"),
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
          move |_, window, cx| git_focus.dispatch_action(&crate::ShowChangesPane, window, cx),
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
      // What runs in every project comes first, then the views of the open one.
      .child(cell().child(self.render_sessions_button(cx)))
      .child(code)
      .child(git)
      // What waits from outside follows Git, where its issues and pull requests belong.
      .child(cell().child(self.render_inbox_button(cx)))
      .child(cell().child(terminal))
      // Terminals are apart from the pages that follow.
      .child(gpui_kit::component::separator::Separator::horizontal().w_5().h_px().my_1().flex_none().color(palette.border))
      .child(extensions)
      // Automations is an extension, so its button sits with the other extension buttons.
      .children(Self::automations_enabled(cx).then(|| cell().child(self.render_automations_button(cx))))
      .children(buttons)
  }

  /// Shows the Explorer beside the editor. Terminals that fill the window give way; docked ones stay.
  pub(super) fn show_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Pages and conversations give way before the terminals, so that an open drawer does not take the click for itself.
    self.leave_settings();
    if self.terminal_visible() && self.shown_terminal_place() == TerminalPlace::Full {
      self.hide_terminal(window, cx);
    } else {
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
      return Label::new(tr("panelsNoTerminalOpen")).text_color(theme.muted_foreground).p_3().into_any_element();
    };
    let Some(node) = arrangement.current().cloned() else {
      return Label::new(tr("panelsNoTerminalOpen")).text_color(theme.muted_foreground).p_3().into_any_element();
    };
    // Several tabs show a strip, also in the computer's own terminal.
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
        strip_tab(SharedString::from(format!("terminal-tab-{key}")), label.clone(), index == arrangement.active, close, cx)
          .keyboard_row(cx)
          .aria_label(label)
          .on_click(cx.listener(move |this, _, window, cx| this.select_terminal_tab(index, window, cx)))
      });
      strip(cx).child(h_flex().flex_1().min_w_0().h_full().gap_1().items_center().children(tabs)).child(
        Button::new("terminal-new-tab")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/plus.svg").size_4())
          .tooltip(tr("panelsNewTerminalTab"))
          .mx_2()
          .on_click(cx.listener(|this, _, window, cx| this.new_terminal(&NewTerminal, window, cx))),
      )
    });
    // Every pane carries its tools (split, new, close, hide), also in the computer's terminal.
    let headers = true;
    let content = v_flex().size_full().children(strip).child(div().flex_1().min_h_0().child(self.render_pane_node(
      &node,
      headers,
      node.panes().len() == 1,
      &root.to_string_lossy(),
      cx,
    )));
    content.into_any_element()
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

  /// The buttons that work on one shell: split it either way, open a new terminal and close this one (after asking). They float
  /// over a shell, or stand in the drawer's row of tabs when it shows only one.
  pub(super) fn pane_tools(&self, terminal: &Entity<Terminal>, cx: &mut Context<Self>) -> Vec<Button> {
    let workspace = cx.entity();
    let id = terminal.entity_id();
    // One button of the group; the click handler gets the window's workspace and this shell.
    let tool = |name: &'static str, icon: &'static str, tooltip: &'static str| {
      Button::new(SharedString::from(format!("terminal-{name}-{id}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path(icon).size_4())
        .tooltip(tooltip)
        .accessibility_label(tooltip)
    };
    let (split_columns, split_rows, new, close) = (workspace.clone(), workspace.clone(), workspace.clone(), workspace);
    let (columns_terminal, rows_terminal, close_terminal) = (terminal.clone(), terminal.clone(), terminal.clone());
    let mut tools = vec![
      tool("split-columns", "icons/square-split-horizontal.svg", tr("panelsSplitTerminal")).on_click(move |_, window, cx| {
        split_columns.update(cx, |this, cx| this.split_pane(columns_terminal.clone(), Direction::Columns, window, cx))
      }),
      tool("split-rows", "icons/square-split-vertical.svg", tr("panelsSplitTerminalVertically"))
        .on_click(move |_, window, cx| split_rows.update(cx, |this, cx| this.split_pane(rows_terminal.clone(), Direction::Rows, window, cx))),
    ];
    // The plus opens a new terminal as a tab of its own; a drawer has that button in its row of tabs.
    if !self.drawer_shown() {
      tools.push(
        tool("new", "icons/plus.svg", tr("panelsNewTerminalT"))
          .on_click(move |_, window, cx| new.update(cx, |this, cx| this.new_terminal(&NewTerminal, window, cx))),
      );
    }
    tools.push(
      tool("close", "icons/trash.svg", tr("panelsCloseTerminal"))
        .on_click(move |_, window, cx| close.update(cx, |this, cx| this.confirm_close_pane(close_terminal.clone(), window, cx))),
    );
    tools
  }

  /// The tools of a shell as a small group over its top right corner, in place of a row of its own, with the button that hides
  /// the terminals. The shell keeps the whole area.
  fn pane_toolbar(&self, terminal: &Entity<Terminal>, can_hide: bool, cx: &mut Context<Self>) -> Div {
    let theme = cx.theme().clone();
    let workspace = cx.entity();
    let id = terminal.entity_id();
    let divider = || div().w_px().h_4().flex_none().bg(theme.border);
    let mut tools = self.pane_tools(terminal, cx);
    // Hiding takes every shell of the dock away, so the button is only on a lone shell; with several, the trash closes just one.
    if can_hide {
      tools.push(
        Button::new(SharedString::from(format!("terminal-hide-{id}")))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/x.svg").size_4())
          .tooltip(tr("panelsHideTerminalJ"))
          .accessibility_label(tr("panelsHideTerminalJ"))
          .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.hide_terminal(window, cx))),
      );
    }
    // A line between each two buttons keeps them apart inside the one frame.
    let parts = tools.into_iter().enumerate().flat_map(|(index, tool)| {
      let line = (index > 0).then(|| divider().into_any_element());
      line.into_iter().chain([tool.into_any_element()])
    });
    h_flex()
      .absolute()
      .top_1()
      .right_2()
      .items_center()
      .gap_0p5()
      .p_0p5()
      .rounded_md()
      .border_1()
      .border_color(theme.border)
      .bg(theme.popover)
      // The group sits over the shell's text: a click on it must not reach the shell, nor the title band under it, where a quick
      // second click would zoom the window.
      .occlude()
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .children(parts)
  }

  /// Asks before closing a shell: it stops the running process and clears the shell's history.
  fn confirm_close_pane(&mut self, terminal: Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    let title = terminal.read(cx).title();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, terminal) = (workspace.clone(), terminal.clone());
      alert
        .centered_modal()
        .title(trf("panelsCloseTerminalTitle", &[&title]))
        .description(tr("panelsStopsRunning"))
        .confirm()
        .ok_text(tr("renderPanelsConfirm"))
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
        .tooltip(|window, cx| Tooltip::new(tr("panelsAccountNeeds")).build(window, cx))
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
    .tooltip(tr("commonOpenInThisPane"))
    .accessibility_label(tr("commonOpenInThisPane"))
    .native_dropdown_menu(move |menu, _, _| {
      let entry = |label: &'static str, icon: &'static str, shown: bool, action: Box<dyn Action>| {
        PopupMenuItem::new(label).icon(Icon::empty().path(icon)).checked(shown).action(action)
      };
      let menu = menu.action_context(focus.clone()).check_side(gpui_kit::component::Side::Right).item(entry(
        "Terminal",
        "icons/terminal.svg",
        false,
        Box::new(crate::ShowTerminalPane),
      ));
      let menu = menu.item(entry(tr("commonBrowser"), "icons/globe.svg", false, Box::new(crate::ShowBrowserPane)));
      // The simulator comes with an extension, which can be switched off.
      if has_simulator {
        menu.item(entry(tr("commonDevice"), "icons/smartphone.svg", simulating, Box::new(crate::ShowSimulatorPane)))
      } else {
        menu
      }
    })
}
