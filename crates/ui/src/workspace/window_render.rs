//! Composes the window from its sidebar, project view and overlays.

use super::{
  render_panels, DraggedLogEdge, GitView, NoDragPreview, SidebarTab, Workspace, ACTIVITY_LOG_MAX_HEIGHT, ACTIVITY_LOG_MIN_HEIGHT, PROJECT_RAIL_WIDTH,
  TITLE_BAR_INSET, TOOLBAR_HEIGHT,
};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    resizable::{h_resizable, resizable_panel, v_resizable},
    spinner::Spinner,
    v_flex, ActiveTheme, Icon, Sizable as _, TitleBar,
  },
  *,
};
use ws_git::Summary;
use ws_storage::TerminalDock as TerminalPlace;

impl Render for Workspace {
  /// Compose the window layout using the visible sidebar, project view, and active overlays.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let commit_shown = self.sidebar_tab == SidebarTab::Git && self.selected_commit.is_some() && self.git_view != GitView::Changes;
    let change_shown = self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes && self.selected_change.is_some();
    let switching = self.switching_branch.is_some()
      && self.sidebar_tab == SidebarTab::Git
      && (commit_shown || change_shown || (self.git_view == GitView::Changes && self.all_changes_open));
    let cloning = self.clone_work.as_ref().is_some_and(|work| self.projects.active.as_ref() == Some(&work.root));
    let editor_area: AnyElement = if cloning {
      // Until checkout finishes, show progress instead of reporting an empty or missing repository.
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Spinner::new()))
            .title(EmptyTitle::new().child(tr("commonCloningRepository")))
            .description(EmptyDescription::new().child(tr("windowRenderProjectOpen"))),
        )
        .into_any_element()
    } else if switching {
      // The commit or change on screen belongs to the branch being left.
      crate::components::skeleton_page()
    } else if commit_shown {
      // The subject is drawn above the details: the title band holds nothing but the window buttons and the project switcher.
      self.commit_view.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Extensions && self.extensions_panel.read(cx).has_selection() {
      self.extension_page.clone().into_any_element()
    } else if let Some(page) =
      self.active_contributed().filter(|view| self.sidebar_tab == SidebarTab::Contributed && view.view.read(cx).page().is_some())
    {
      page.page.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes && self.all_changes_open {
      self.all_changes.clone().into_any_element()
    } else if change_shown {
      // The header stays above the diff: the title band holds nothing but the window buttons and the project switcher.
      self.change_view.clone().into_any_element()
    } else if self.sidebar_tab == SidebarTab::Git && self.git_view == GitView::Changes {
      let changed = self.git.as_ref().map_or(0, Summary::changed);
      let (title, description): (_, SharedString) = if let Some(error) = self.git.as_ref().and_then(|git| git.status_error.clone()) {
        // The read failed: an empty list is not a clean tree.
        (tr("windowRenderGitStatus"), error.into())
      } else if changed == 0 {
        let description = match self.git.as_ref().and_then(|git| git.sync.as_ref()).filter(|sync| sync.ahead > 0) {
          Some(sync) => trf("windowRenderLocalCommit", &[&sync.ahead, &(if sync.ahead == 1 { " is" } else { "s are" }), &sync.remote]).into(),
          None => tr("windowRenderWorkingTree").into(),
        };
        (tr("windowRenderNoLocal"), description)
      } else {
        (tr("windowRenderSelectChanged"), tr("windowRenderChooseFile").into())
      };
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/file-diff.svg")))
            .title(EmptyTitle::new().child(title))
            .description(EmptyDescription::new().child(description)),
        )
        .into_any_element()
    } else if self.sidebar_tab == SidebarTab::Git && self.sidebar_visible && !self.zen && self.git.is_some() {
      Empty::new()
        .size_full()
        .child(
          EmptyHeader::new()
            .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/git-compare.svg")))
            .title(EmptyTitle::new().child(tr("windowRenderSelectChange"))),
        )
        .into_any_element()
    } else if let Some(side) = self.file_actions.visible_side(cx) {
      h_resizable("editor-side-split").child(resizable_panel().child(self.dock.clone())).child(resizable_panel().child(side)).into_any_element()
    } else {
      self.dock.clone().into_any_element()
    };
    let reviewing = self.sidebar_tab == SidebarTab::Git && self.sidebar_visible && !self.zen && self.git.is_some();
    // One row runs over the side panel and the editor: what the panel shows, then the editor's tabs. With two editors side by side the
    // row is the first one's; the second has a strip of its own.
    let tab_row = !self.zen && !self.full_area_open();
    // The editor draws no strip of its own: the row under the title band carries its tabs.
    let tabs_above = tab_row;
    // The pages of the extensions, of the contributed views and of Git have no editor tabs: no empty row is left over them.
    let pages_with_tabs = !matches!(self.sidebar_tab, SidebarTab::Extensions | SidebarTab::Contributed | SidebarTab::Git);
    self.editor_panel.update(cx, |panel, cx| panel.set_tabs_above(tabs_above, cx));
    // The button of the strip that shows the lower terminal is lit while that terminal is there.
    let bottom_terminal = self.terminal_open && !self.system_terminal && self.terminal_place == TerminalPlace::Bottom;
    self.editor_panel.update(cx, |panel, _| panel.set_bottom_terminal(bottom_terminal));
    // The pages of the extensions have no line under the strip: the side panel and the page beside it are one surface.
    let strip_line = !(self.sidebar_visible && matches!(self.sidebar_tab, SidebarTab::Extensions | SidebarTab::Contributed | SidebarTab::Git));
    self.editor_panel.update(cx, |panel, _| panel.set_strip_line(strip_line));
    // The plus button that opens a view in the pane ends the list of open files, in each group's strip.
    let simulator = self.simulator_view();
    let menu = render_panels::PaneMenu {
      simulating: self.sidebar_tab == SidebarTab::Contributed && simulator.is_some() && self.contributed_tab == simulator,
      has_simulator: simulator.is_some(),
      focus: self.focus_handle.clone(),
    };
    let add = |id: &'static str| {
      let menu = menu.clone();
      Some(std::rc::Rc::new(move || render_panels::pane_add_button(id, menu.clone()).into_any_element()) as std::rc::Rc<dyn Fn() -> AnyElement>)
    };
    // Only the rightmost group of a split has the plus button; the first editor has none.
    self.editor_panel.update(cx, |panel, _| panel.set_group_add(None));
    // Two editors: each group keeps its own tab strip under the title band, which holds nothing of the pages.
    let maximized = self.split_maximized;
    // The first group has its own maximize button while two groups are shown.
    let split_shown = self.split_open && self.split_editor.is_some() && tab_row && !reviewing;
    self.editor_panel.update(cx, |panel, _| {
      panel.set_maximizing(split_shown.then_some(self.first_maximized));
      panel.set_maximizes_first(true);
    });
    if let Some(split) = self.split_editor.clone() {
      split.update(cx, |panel, cx| {
        panel.set_group_add(add("group-pane-open"));
        panel.set_tabs_above(false, cx);
        // Empty, the second group offers the surfaces that can fill it.
        panel.set_surfaces(Some(simulator.is_some()));
        // The second group has the button that gives it the whole area.
        panel.set_maximizing(Some(maximized));
      });
    }
    // Under Changes the dock is not drawn, so tabs that have no row of their own are put over the diff; choosing one goes back to the files.
    let editor_area = match !tabs_above && self.editor_panel.read(cx).has_tabs() && reviewing {
      true => {
        let tabs = self.editor_panel.update(cx, |panel, cx| panel.detached_tabs(cx));
        v_flex()
          .size_full()
          .child(div().id("changes-tabs").flex_none().child(tabs).on_click(cx.listener(|this, _, window, cx| this.show_code(window, cx))))
          .child(div().flex_1().min_h_0().w_full().child(editor_area))
          .into_any_element()
      }
      false => editor_area,
    };
    // Choose the editor surface before attaching the independently visible panels.
    let editor_area = if !cloning && self.active_project_missing() && !self.editor_panels().any(|panel| panel.read(cx).has_unsaved_tabs()) {
      self.render_missing_project(cx)
    } else if self.projects.active.is_none() && !self.editor_panels().any(|panel| panel.read(cx).has_tabs()) {
      // No project is open (every favorite was removed): say so instead of showing an empty editor. Files that are open, such as
      // recovered edits, keep the editor.
      // One button, which opens the same project menu as the folder button of the title band.
      v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .child(
          Button::new("no-project-choose")
            .primary()
            .icon(Icon::empty().path("icons/folder-open.svg"))
            .label(tr("commonChooseAProject"))
            .on_click(cx.listener(|this, _, window, cx| this.set_projects_menu(true, window, cx))),
        )
        .into_any_element()
    } else {
      editor_area
    };
    // In the second editor's place the terminals are drawn with that group, below.
    let terminal_shown = self.terminal_visible() && !self.terminal_in_split();
    let main_area = if terminal_shown && self.shown_terminal_place() == TerminalPlace::Bottom {
      v_resizable("bottom-terminal-split")
        .child(resizable_panel().child(editor_area))
        .child(resizable_panel().size(window.rem_size() * 15.).child(self.render_terminal_area(cx)))
        .into_any_element()
    } else if terminal_shown && self.shown_terminal_place() == TerminalPlace::Right {
      // The terminals open over the right of the editor instead of squeezing it; the sidebar and the status bar stay.
      self.over_editor(editor_area, self.render_terminal_area(cx).into_any_element(), &palette, cx)
    } else if terminal_shown {
      self.render_terminal_area(cx).into_any_element()
    } else {
      editor_area
    };
    // While the terminal panel is dragged, the places it can go are drawn over the main area.
    let main_area = match self.terminal_drop_zones(cx) {
      Some(zones) => div().relative().size_full().child(main_area).child(zones).into_any_element(),
      None => main_area,
    };
    // The saved sidebar width, kept inside the range the panel allows. The settings views' menus have it too.
    let sidebar_width = crate::settings::sidebar_width(&self.settings, cx);
    // The menu and the page of the settings view that is open, taken from its entity; they are drawn in place of
    // everything right of the rail.
    let settings_parts =
      if let Some(settings) = self.app_settings.clone() { Some(settings.update(cx, |settings, cx| settings.parts(window, cx))) } else { None };
    // The browser's view is native and lies over everything drawn here, so each frame says whether it may show.
    self.sync_browser(split_shown && !self.full_area_open() && !self.first_maximized, window, cx);
    let content = h_flex()
      .flex_1()
      .min_h_0()
      // The project rail runs down the left edge, under the title band.
      .when(!self.zen, |row| row.child(self.render_project_rail(cx)))
      // Settings take everything right of the rail: neither the column of threads nor a panel or status bar stays beside them.
      .child(if let Some((menu, body)) = settings_parts {
        self.render_settings_page(menu, body, cx)
      } else {
        self.beside_navigator(
          h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(if self.full_area_open() {
              // The terminals take the whole window under the title band: no sidebar and no status bar, like a terminal window. The activity row
              // stays above them, so every view can still be chosen. The status bar stays under the
              // terminals; the other full-width views have none.
              if let Some(chat) = self.shown_chat.clone() {
                // The terminal drawer is under the conversation, with a line between them.
                let drawer = self.drawer_open;
                let above = self.render_chat_with_side(chat, window.rem_size(), cx);
                let shown = self.with_terminal_drawer(above, drawer, window.rem_size(), cx);
                v_flex()
                  .flex_1()
                  .min_w_0()
                  .h_full()
                  .child(div().flex_1().min_h_0().w_full().child(shown))
                  .when(!self.settings.read(cx).preferences.hide_status_footer, |column| column.child(self.render_status_footer(cx)))
                  .into_any_element()
              } else if self.composer.is_some() {
                let composer = self.render_composer_with_panels(window, cx);
                v_flex()
                  .flex_1()
                  .min_w_0()
                  .h_full()
                  .child(div().flex_1().min_h_0().w_full().child(composer))
                  .when(!self.settings.read(cx).preferences.hide_status_footer, |column| column.child(self.render_status_footer(cx)))
                  .into_any_element()
              } else if let Some(page) = self.automations_page.clone().filter(|_| self.automations_open) {
                div().flex_1().min_w_0().h_full().child(page).into_any_element()
              } else {
                // Chosen from the plus button, the terminals sit under the tab row like the other views and the row stays to switch back.
                let tab_row = self.terminal_pane_tab.then(|| self.render_tab_row(false, false, cx));
                v_flex().flex_1().min_w_0().h_full().children(tab_row).child(div().flex_1().min_h_0().w_full().child(main_area)).into_any_element()
              }
            } else {
              // Keep the editor layout identical when the left panel is hidden.
              let main_column = v_flex()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .child(div().flex_1().min_h_0().min_w_0().w_full().overflow_hidden().child(main_area))
                .when(!self.zen && self.problems_open && self.sidebar_tab != SidebarTab::Git, |column| {
                  column.children(self.render_problems_panel(cx))
                })
                .when(!self.zen && self.sidebar_tab != SidebarTab::Git, |column| column.children(self.render_debug_panel(cx)));
              let below = if !self.sidebar_visible || self.zen {
                div().flex_1().min_w_0().h_full().child(main_column).into_any_element()
              } else {
                // The group's content (the all-changes toolbar, for one) has a minimum width; `min_w_0` keeps it from pushing the group past
                // the window edge when the window is made narrow.
                div()
                  .flex_1()
                  .min_w_0()
                  .h_full()
                  .overflow_hidden()
                  .child(
                    h_resizable("side-panel-split")
                      // The width the user dragged the sidebar to is saved when the drag ends, so that it comes back at the next start.
                      .on_resize({
                        let settings = self.settings.clone();
                        move |state, _, cx| {
                          let Some(width) = state.read(cx).sizes().first().map(|width| f32::from(*width).round() as u32) else { return };
                          if settings.read(cx).preferences.sidebar_width != Some(width) {
                            settings.update(cx, |model, cx| {
                              model.preferences.sidebar_width = Some(width);
                              cx.notify();
                            });
                          }
                        }
                      })
                      // `fixed`: the panel keeps the width the user gave it when the window is resized; only the main area changes.
                      .child(
                        resizable_panel()
                          .size(sidebar_width)
                          .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
                          .fixed()
                          .child(if tab_row {
                            // The row is cut at the panel's edge, so the line between the panel and the editor runs up through it.
                            v_flex()
                              .size_full()
                              .child(div().flex_1().min_h_0().w_full().child(self.render_sidebar(window, cx)))
                              .child(self.edge_probe(cx))
                              .into_any_element()
                          } else {
                            self.render_sidebar(window, cx).into_any_element()
                          }),
                      )
                      // The status bar belongs to the editor: the panel runs down to the bottom of the window.
                      .child(resizable_panel().child(if tab_row {
                        v_flex()
                          .size_full()
                          // The editor's tabs are the row over its area, under the title band.
                          .children(pages_with_tabs.then(|| self.render_tab_row(tabs_above, reviewing, cx)))
                          .child(div().flex_1().min_h_0().w_full().child(main_column))
                          .into_any_element()
                      } else {
                        main_column.into_any_element()
                      })),
                  )
                  .into_any_element()
              };
              let column = v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                // With the side panel shown the row is cut into its two parts, one over the panel and one over the editor.
                .children((tab_row && !self.sidebar_visible).then(|| self.render_tab_row(tabs_above, reviewing, cx)))
                .child(h_flex().flex_1().min_h_0().w_full().child(below))
                .into_any_element();
              // Two editors split the whole area under the title band, the tab row included: the first with the side panel and its
              // row, the second with a strip of its own from the top edge down.
              match self.split_editor.as_ref().filter(|_| self.split_open && tab_row && !reviewing && !self.first_maximized) {
                Some(side) => {
                  // The terminals chosen from the plus button take this group's place, under a row of their own.
                  let second = if let Some(page) = self.split_page() {
                    self.render_split_browser(page, cx)
                  } else if self.terminal_in_split() && self.terminal_visible() && !(self.device_in_split() && self.second_device_active) {
                    self.render_split_terminal(cx)
                  } else if self.device_in_split() {
                    self.render_split_device(cx)
                  } else {
                    side.clone().into_any_element()
                  };
                  // The left edge of the second group is measured, so its strip in the title band starts there.
                  let second = div().relative().size_full().child(second).child(self.edge_probe_left(&self.split_edge, cx)).into_any_element();
                  // Maximized, the second group takes the editor's whole area: the first group's column is not drawn, but the side panel,
                  // which that column carries, stays at its width and the second group fills the rest.
                  if self.split_maximized {
                    let side_panel = (self.sidebar_visible && !self.zen).then(|| {
                      v_flex()
                        .flex_none()
                        .w(sidebar_width)
                        .h_full()
                        .overflow_hidden()
                        .border_r_1()
                        .border_color(palette.border)
                        .child(div().flex_1().min_h_0().w_full().child(self.render_sidebar(window, cx)))
                        // The panel's edge is measured here, so the title band's parts line up with it as they do with the column.
                        .child(self.edge_probe(cx))
                    });
                    h_flex()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .overflow_hidden()
                      .children(side_panel)
                      .child(div().flex_1().min_w_0().h_full().overflow_hidden().child(second))
                      .into_any_element()
                  } else {
                    div()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .overflow_hidden()
                      .child(
                        // The group's id changes with the state, so the widths start again from the sizes of that state.
                        h_resizable(if self.split_expanded { "editable-editor-split-expanded" } else { "editable-editor-split" })
                          .child(resizable_panel().child(column))
                          .child(if self.split_expanded {
                            resizable_panel().size(window.rem_size() * 16.).child(second)
                          } else {
                            // The second group takes about a third of the width at first; the handle moves it from there.
                            resizable_panel().size(window.viewport_size().width * 0.3).child(second)
                          }),
                      )
                      .into_any_element()
                  }
                }
                None => column,
              }
            })
            .into_any_element(),
          cx,
        )
      })
      .into_any_element();
    v_flex()
      .id("workspace")
      // The debugger's keys are bound only while there is a session.
      .key_context(if self.debugging.is_some() { "Workspace Debugging" } else { "Workspace" })
      .track_focus(&self.focus_handle)
      // A click that reaches the application is outside the browser's page, so the keyboard comes back from it.
      .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
        for tab in &this.browsers {
          tab.view.read(cx).release_keyboard();
        }
      }))
      .when(self.full_area_open() || self.terminal_visible(), |this| {
        let command_held = window.modifiers().secondary(cx);
        this.on_modifiers_changed(move |event, window, cx| {
          if event.modifiers.secondary(cx) != command_held {
            window.refresh();
          }
        })
      })
      .on_action(cx.listener(Self::add_project))
      .on_action(cx.listener(Self::open_settings))
      .on_action(cx.listener(Self::focus_settings_search))
      .on_action(cx.listener(Self::add_profile))
      .on_action(cx.listener(Self::edit_profiles))
      .on_action(cx.listener(Self::log_out_profile))
      .on_action(cx.listener(Self::check_for_updates))
      .on_action(cx.listener(Self::search_project))
      .on_action(cx.listener(Self::go_to_file))
      .on_action(cx.listener(Self::open_command_palette))
      .on_action(cx.listener(Self::show_branch_stashes))
      .on_action(cx.listener(Self::commit_staged_changes))
      .on_action(cx.listener(Self::continue_git_operation))
      .on_action(cx.listener(Self::confirm_history_rewrite))
      .on_action(cx.listener(Self::open_commit_sequence))
      .on_action(cx.listener(Self::skip_git_operation))
      .on_action(cx.listener(Self::abort_git_operation))
      .on_action(cx.listener(Self::confirm_enable_language_servers))
      .on_action(cx.listener(Self::trust_project))
      .on_action(cx.listener(Self::revoke_project_trust))
      .on_action(cx.listener(Self::open_search_results))
      .on_action(cx.listener(Self::new_terminal))
      .on_action(cx.listener(Self::toggle_side_panel))
      .on_action(cx.listener(Self::toggle_bottom_terminal))
      .on_action(cx.listener(Self::show_full_terminal))
      .on_action(cx.listener(Self::toggle_terminal))
      .on_action(cx.listener(Self::toggle_all_changes))
      .on_action(cx.listener(Self::open_changed_file))
      .on_action(cx.listener(Self::run_file_command))
      .on_action(cx.listener(Self::run_file_location))
      .on_action(cx.listener(Self::split_right))
      .on_action(cx.listener(Self::view_on_host))
      .on_action(cx.listener(Self::split_down))
      .on_action(cx.listener(Self::save_file))
      .on_action(cx.listener(Self::toggle_editor_split))
      .on_action(cx.listener(Self::toggle_split_expand))
      .on_action(cx.listener(Self::toggle_split_maximize))
      .on_action(cx.listener(Self::toggle_first_maximize))
      .on_action(cx.listener(Self::toggle_activity_log_action))
      .on_action(cx.listener(Self::new_thread))
      .on_action(cx.listener(Self::toggle_terminal_dock))
      .on_action(cx.listener(Self::show_project_scripts))
      .on_action(cx.listener(Self::show_project_tests))
      .on_action(cx.listener(Self::show_projects_dashboard))
      .on_action(cx.listener(Self::add_folder_to_window))
      .on_action(cx.listener(Self::run_test_at_cursor))
      .on_action(cx.listener(Self::debug_test_at_cursor))
      .on_action(cx.listener(Self::toggle_breakpoint))
      .on_action(cx.listener(Self::debug_continue))
      .on_action(cx.listener(Self::debug_pause))
      .on_action(cx.listener(Self::debug_step_over))
      .on_action(cx.listener(Self::debug_step_into))
      .on_action(cx.listener(Self::debug_step_out))
      .on_action(cx.listener(Self::debug_stop))
      .on_action(cx.listener(Self::show_reflog))
      .on_action(cx.listener(Self::show_commit_graph))
      .on_action(cx.listener(Self::show_stashes))
      .on_action(cx.listener(Self::show_bisect))
      .on_action(cx.listener(Self::show_lfs))
      .on_action(cx.listener(Self::terminal_single_pane))
      .on_action(cx.listener(Self::terminal_two_columns))
      .on_action(cx.listener(Self::terminal_two_rows))
      .on_action(cx.listener(Self::terminal_grid))
      .on_action(cx.listener(Self::show_command_history))
      .on_action(cx.listener(Self::export_terminal_output))
      .on_action(cx.listener(Self::save_template))
      .on_action(cx.listener(Self::new_from_template))
      .on_action(cx.listener(Self::edit_theme_colors))
      .on_action(cx.listener(Self::toggle_zen_mode))
      .on_action(cx.listener(Self::layout_editor))
      .on_action(cx.listener(Self::layout_terminal_below))
      .on_action(cx.listener(Self::layout_terminal_beside))
      .on_action(cx.listener(Self::export_changes_patch))
      .on_action(cx.listener(Self::import_patch))
      .on_action(cx.listener(Self::copy_permalink))
      .on_action(cx.listener(Self::show_submodules))
      .on_action(cx.listener(Self::search_commit_messages))
      .on_action(cx.listener(Self::search_commit_changes))
      .on_action(cx.listener(Self::show_notifications))
      .on_action(cx.listener(Self::show_workflow_runs))
      .on_action(cx.listener(Self::edit_shortcuts))
      .on_action(cx.listener(Self::show_packages))
      .on_action(cx.listener(Self::set_environment_variable))
      .on_action(cx.listener(Self::switch_environment))
      .on_action(cx.listener(Self::show_welcome))
      .on_action(cx.listener(Self::rename_symbol))
      .on_action(cx.listener(Self::go_to_symbol_in_project))
      .on_action(cx.listener(Self::export_workspace))
      .on_action(cx.listener(Self::import_workspace))
      .on_action(cx.listener(Self::restore_from_backup))
      .on_action(cx.listener(Self::restore_from_r2))
      .on_action(cx.listener(Self::back_up_now))
      .on_action(cx.listener(Self::verify_backup))
      .on_action(cx.listener(Self::show_backup_settings))
      .on_action(cx.listener(Self::new_ssh_terminal))
      .on_action(cx.listener(Self::review_pull_request))
      .on_action(cx.listener(Self::show_files_pane))
      .on_action(cx.listener(Self::show_changes_pane))
      .on_action(cx.listener(Self::show_terminal_pane))
      .on_action(cx.listener(Self::show_browser_pane))
      .on_action(cx.listener(Self::show_simulator_pane))
      .on_action(cx.listener(Self::stop_terminal_command))
      .on_action(cx.listener(Self::show_running_commands))
      .on_action(cx.listener(Self::show_git_policy))
      .on_action(cx.listener(Self::control_script))
      .on_action(cx.listener(Self::add_project_action))
      .on_action(cx.listener(Self::format_document))
      .on_action(cx.listener(Self::find_in_file))
      .on_action(cx.listener(Self::replace_in_file))
      .on_action(cx.listener(Self::select_next_occurrence))
      .on_action(cx.listener(Self::add_line_comment))
      .on_action(cx.listener(Self::remove_line_comment))
      .on_action(cx.listener(Self::toggle_line_comment))
      .on_action(cx.listener(Self::toggle_block_comment))
      .on_action(cx.listener(Self::go_to_line))
      .on_action(cx.listener(Self::insert_snippet))
      .on_action(cx.listener(Self::show_outline))
      .on_action(cx.listener(Self::format_selection))
      .on_action(cx.listener(Self::next_problem))
      .on_action(cx.listener(Self::previous_problem))
      .on_action(cx.listener(Self::find_references))
      .on_action(cx.listener(Self::debug_node_file))
      .on_action(cx.listener(Self::move_line_up))
      .on_action(cx.listener(Self::move_line_down))
      .on_action(cx.listener(Self::duplicate_line_up))
      .on_action(cx.listener(Self::duplicate_line_down))
      .on_action(cx.listener(Self::delete_line))
      .on_action(cx.listener(Self::cut_editor_text))
      .on_action(cx.listener(Self::close_tab))
      .on_action(cx.listener(Self::close_focused_pane))
      .on_action(cx.listener(Self::restart_focused_pane))
      .on_action(cx.listener(Self::mention_projects))
      .on_action(cx.listener(Self::show_shortcuts))
      .on_action(cx.listener(Self::close_image_preview))
      .on_action(cx.listener(Self::clear_thread_selection))
      .on_action(cx.listener(Self::toggle_problems))
      .on_action(cx.listener(Self::select_previous_row))
      .on_action(cx.listener(Self::select_next_row))
      .relative()
      .size_full()
      .bg(crate::theme::surface(theme.background, cx))
      .text_color(theme.foreground)
      .text_size(FONT_SIZE)
      // The welcome screen stands in for everything under the root, which keeps handling the commands.
      .map(|root| {
        if self.welcome_open {
          return root.child(self.render_welcome(cx));
        }
        root
          .children(self.render_branch_menu(window, cx))
          .children(self.render_projects_menu(window, cx))
          .children(self.render_image_preview(cx))
          .child(
            TitleBar::new()
              .h(TOOLBAR_HEIGHT)
              .pl(TITLE_BAR_INSET)
              .bg(crate::theme::surface(palette.rail, cx))
              // The line under the band runs the whole width of the window on every screen, across the sidebar too.
              .border_b_1()
              .border_color(palette.border)
              .child(if self.zen {
                // Nothing but the way out: the band stays for the window buttons and to move the window.
                let focus = self.focus_handle.clone();
                h_flex().size_full().items_center().justify_end().pr_3().child(
                  Button::new("leave-zen")
                    .ghost()
                    .xsmall()
                    .label(tr("windowRenderLeaveZen"))
                    .on_click(move |_, window, cx| focus.dispatch_action(&crate::ToggleZenMode, window, cx)),
                )
              } else {
                // The window buttons and the project switcher on the left; at the right, the editor's layout buttons (bottom terminal and
                // split) while the Code view is chosen. The rest of the band moves the window and stays empty.
                // A conversation on screen brings its own two switches (terminal drawer, right panel) to the same place.
                // Settings have no panels to switch.
                let layout = match self.shown_chat.clone().filter(|_| self.app_settings.is_none()) {
                  Some(chat) => {
                    let (drawer, side) = (self.drawer_open, self.side_open(cx));
                    Some(chat.update(cx, |chat, cx| chat.layout_buttons(drawer, side, cx).into_any_element()))
                  }
                  None if self.app_settings.is_some() => None,
                  None if self.composer.is_some() => self.composer_layout_buttons(cx),
                  None => (!self.full_area_open() && self.sidebar_visible && self.sidebar_tab == SidebarTab::Explorer)
                    .then(|| self.editor_panel.read(cx).layout_buttons().into_any_element()),
                };
                // A press on a control stays with it: two quick clicks there must not zoom the window, as they do on the empty band.
                let keep = |control: Div| control.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                h_flex()
                  .size_full()
                  .relative()
                  .items_center()
                  .child(keep(div().h_full().flex_none()).child(self.render_project_switcher(cx)))
                  .children(layout.map(|layout| keep(div()).absolute().top_0().bottom_0().right_2().flex().items_center().child(layout)))
              }),
          )
          .child(
            div().relative().flex().flex_col().flex_1().min_h_0().child(match &self.activity_log {
              // Overlay the workspace content; the log button stays in the rail.
              // The content keeps its size, and the grip on the top edge resizes the panel.
              Some((log, _)) => div()
                .relative()
                .flex_1()
                .min_h_0()
                .on_drag_move::<DraggedLogEdge>(cx.listener(|this, event: &DragMoveEvent<DraggedLogEdge>, _, cx| {
                  let height = (event.bounds.bottom() - event.event.position.y).clamp(ACTIVITY_LOG_MIN_HEIGHT, ACTIVITY_LOG_MAX_HEIGHT);
                  if this.activity_log_height != height {
                    this.activity_log_height = height;
                    cx.notify();
                  }
                }))
                .child(v_flex().size_full().child(content))
                .child(
                  div()
                    .absolute()
                    .left(PROJECT_RAIL_WIDTH)
                    .right_0()
                    .bottom_0()
                    .h(self.activity_log_height)
                    .bg(palette.background)
                    .border_t_1()
                    .border_color(palette.border)
                    .occlude()
                    .child(log.clone())
                    .child(
                      div()
                        .id("activity-log-grip")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h_1()
                        .cursor_row_resize()
                        .hover(|grip| grip.bg(palette.accent))
                        .on_drag(DraggedLogEdge, |_, _, _, cx| cx.new(|_| NoDragPreview)),
                    ),
                )
                .into_any_element(),
              None => content,
            }),
          )
      })
  }
}
