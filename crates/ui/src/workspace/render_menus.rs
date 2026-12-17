//! Status bar, branch picker and repository switcher.

use super::*;
use crate::ShowShortcuts;
use gpui_kit::component::separator::Separator;

/// A solid version of the Kit folder glyph for the open project menu.
const FILLED_FOLDER_ICON: &[u8] =
  br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linejoin="round">
  <path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>
</svg>"#;

impl Workspace {
  /// Render the simulator's categorized controls over the right side of the workspace.
  pub(super) fn render_simulation_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let row = |id, title: &'static str, description: &'static str, index: usize, cx: &mut Context<Self>| {
      h_flex()
        .items_start()
        .gap_3()
        .py_3()
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
            .child(div().text_sm().text_color(palette.text_secondary).child(description)),
        )
        .child(Switch::new(id).checked(self.simulation_project_marks[index]).on_click(cx.listener(move |this, checked: &bool, _, cx| {
          // Change only the preview state; the real repository and terminal remain untouched.
          this.simulation_project_marks[index] = *checked;
          cx.notify();
        })))
    };
    div()
      .id("simulation-panel")
      .absolute()
      .right_0()
      .top_0()
      .bottom_0()
      .w_80()
      .max_w_full()
      .bg(palette.background)
      .border_l_1()
      .border_color(palette.border)
      .shadow_lg()
      .occlude()
      .child(
        v_flex()
          .size_full()
          .p_4()
          .gap_3()
          .child(h_flex().items_center().justify_between().child(Label::new("Simulation").font_weight(FontWeight::SEMIBOLD)).child(
            Button::new("simulation-panel-close").ghost().xsmall().icon(IconName::Close).tooltip("Close simulation controls").on_click(cx.listener(
              |this, _, _, cx| {
                this.simulation_panel_open = false;
                cx.notify();
              },
            )),
          ))
          .child(div().text_sm().text_color(palette.text_secondary).child("Preview indicators on the active project tab."))
          .child(Label::new("Git").font_weight(FontWeight::SEMIBOLD))
          .child(row("simulation-changes", "Uncommitted changes", "Show a dot when the project has uncommitted changes.", 0, cx))
          .child(row("simulation-push", "Commits to push", "Show an arrow when commits are waiting to be pushed.", 1, cx))
          .child(Label::new("Terminal").font_weight(FontWeight::SEMIBOLD))
          .child(row("simulation-terminal", "Running command", "Show the terminal indicator while a command is running.", 2, cx)),
      )
  }

  /// Renders the title-band buttons for the left sidebar, bottom terminal, and right AI panel.
  pub(super) fn render_panel_controls(&self, cx: &App) -> impl IntoElement {
    let palette = colors(cx);
    let button = |id, icon, label, selected, fill: Div| {
      Button::new(id)
        .custom(
          ButtonCustomVariant::new(cx)
            .color(gpui_kit::transparent_black())
            .foreground(palette.rail_text)
            // Match the rounded hover fill used by Add project in the same title band.
            .hover(palette.rail_hover)
            .active(palette.rail_hover),
        )
        .selected(selected)
        .cursor_pointer()
        .size_7()
        .p_0()
        .rounded_md()
        // Fill only the open pane inside the Kit icon so the button keeps a transparent selected state.
        .child(
          div()
            .relative()
            .size_4()
            .when(selected, |glyph| {
              glyph.child(div().absolute().inset_0p5().rounded_sm().overflow_hidden().child(fill.absolute().bg(palette.rail_text)))
            })
            .child(Icon::empty().path(icon).size_4()),
        )
        .accessibility_label(label)
        .tooltip(label)
    };
    // Dispatch through the workspace so the controls also work when a child panel owns focus.
    let focus = self.focus_handle.clone();
    let sidebar = button(
      "toggle-sidebar",
      "icons/panel-left.svg",
      "Toggle Sidebar",
      self.sidebar_visible && !self.full_area_open(),
      div().left_0().top_0().bottom_0().w_1(),
    )
    .disabled(self.full_area_open())
    .on_click(move |_, window, cx| focus.dispatch_action(&ToggleSidebar, window, cx));
    let focus = self.focus_handle.clone();
    let bottom = button(
      "toggle-bottom-terminal",
      "icons/panel-bottom.svg",
      "Toggle Bottom Terminal",
      self.terminal_open && self.terminal_place == TerminalPlace::Bottom && !self.full_area_open(),
      div().left_0().right_0().bottom_0().h_1(),
    )
    .on_click(move |_, window, cx| focus.dispatch_action(&ToggleBottomTerminal, window, cx));
    // Pack the controls together so their icons read as one group.
    h_flex().flex_none().items_center().child(sidebar).child(bottom)
  }

  /// Give a menu list a scrollbar strip only when its content exceeds the viewport.
  fn scrolling_list(list: Stateful<Div>, scroll: &ScrollHandle, id: &'static str, workspace: &Entity<Self>, cx: &App) -> Div {
    let overflows = scroll.max_offset().y > Pixels::ZERO;
    let (scroll, workspace) = (scroll.clone(), workspace.clone());
    h_flex()
      .items_stretch()
      .child(div().flex_1().min_w_0().bg(colors(cx).background).child(list).on_children_prepainted({
        let scroll = scroll.clone();
        move |_, window, cx| {
          if overflows != (scroll.max_offset().y > Pixels::ZERO) {
            let workspace = workspace.clone();
            window.defer(cx, move |_, cx| workspace.update(cx, |_, cx| cx.notify()));
          }
        }
      }))
      .when(overflows, |row| row.child(crate::components::scrollbar_strip(&scroll, id, cx)))
  }

  /// Shows the branch, the sync button and the problem counts on the left, and the open file status on the right.
  pub(super) fn render_status_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let file = self.focused_editor(window, cx).read(cx).status(cx);
    // Share the status surface with the window chrome in both appearances.
    let mut bar = StatusBar::new().bg(palette.rail).border_color(palette.border).text_color(palette.text_secondary);
    // Status controls use the same muted foreground as the file details until hovered.
    let status_variant = || {
      ButtonCustomVariant::new(cx).color(gpui_kit::transparent_black()).foreground(palette.text_secondary).hover(palette.hover).active(palette.hover)
    };
    if let Some(git) = &self.git {
      // A `*` marks uncommitted changes and a `+` commits waiting to be pushed.
      let (changed, push) = git.status();
      let label = format!("{}{}{}", git.branch, if changed > 0 { "*" } else { "" }, if push { "+" } else { "" });
      bar = bar
        .left(
          Button::new("status-branch")
            .custom(status_variant())
            .xsmall()
            .icon(Icon::empty().path("icons/git-branch.svg"))
            .label(label)
            .tooltip("Current branch"),
        )
        .left(
          Button::new("status-sync")
            .custom(status_variant())
            .xsmall()
            .icon(Icon::empty().path("icons/refresh-cw.svg"))
            .tooltip("Sync with the remote")
            .on_click(cx.listener(|this, _, window, cx| this.sync_remote(window, cx))),
        );
    }
    if let Some(root) = self.projects.active.as_ref().filter(|_| self.editor_panels().any(|panel| panel.read(cx).has_language_server())) {
      let (errors, warnings) = self
        .editor_panels()
        .map(|panel| panel.read(cx).problem_counts(root))
        .fold((0, 0), |(errors, warnings), (next_errors, next_warnings)| (errors + next_errors, warnings + next_warnings));
      bar = bar.left(
        Button::new("status-problems")
          .custom(status_variant())
          .xsmall()
          .selected(self.problems_open)
          .child(
            h_flex()
              .gap_1()
              .items_center()
              .child(Icon::empty().path("icons/circle-x.svg").size_3())
              .child(errors.to_string())
              .child(Icon::empty().path("icons/triangle-alert.svg").size_3())
              .child(warnings.to_string()),
          )
          .tooltip("Problems")
          .on_click(cx.listener(|this, _, _, cx| {
            this.problems_open = !this.problems_open;
            cx.notify();
          })),
      );
    }
    // The trust of the open project decides what runs for it (scripts, language servers, agent instructions, credentials), so it is
    // always in sight: a trusted project opens the Trust page, an untrusted one asks for trust.
    if let Some(root) = self.projects.active.as_ref() {
      let trusted = self.project_trusted(root, cx);
      bar = bar.left(
        Button::new(if trusted { "status-trusted" } else { "status-untrusted" })
          .custom(status_variant())
          .xsmall()
          .icon(Icon::empty().path(if trusted { "icons/shield-check.svg" } else { "icons/shield-alert.svg" }))
          .label(if trusted { "Trusted" } else { "Restricted" })
          .tooltip(if trusted {
            "This project is trusted. Open the trust settings."
          } else {
            "This project is restricted: it runs no scripts, language servers or agent instructions and receives no secrets. Click to trust it."
          })
          .on_click(cx.listener(move |this, _, window, cx| {
            if trusted {
              this.open_settings_page("Trust", window, cx);
            } else {
              this.trust_project(&TrustProject, window, cx);
            }
          })),
      );
    }
    // A failed, missing or stale backup stays in sight until it is dealt with.
    if let Some((label, tip)) = self.backup_status_button(cx) {
      bar = bar.left(
        Button::new("status-backup")
          .custom(status_variant())
          .xsmall()
          .icon(Icon::empty().path("icons/triangle-alert.svg"))
          .label(label)
          .tooltip(tip)
          .on_click(cx.listener(|this, _, window, cx| this.open_settings_page("Backup", window, cx))),
      );
    }
    // Keep attribution with the cursor status and show the full commit details on hover.
    if let Some(blame) = self.focused_editor(window, cx).read(cx).active_line_blame(cx) {
      bar = bar.right(
        Button::new("status-blame")
          .custom(status_variant())
          .xsmall()
          .label(format!("{} · {}", blame.author, &blame.commit[..7]))
          .tooltip(format!("{} · {}", blame.commit, blame.summary)),
      );
      // Separate attribution from cursor and file details without adding a divider when attribution is absent.
      if !file.is_empty() {
        bar = bar.right(Separator::vertical().h_4().color(palette.border));
      }
    }
    for item in file {
      bar = bar.right(item);
    }
    bar.right(
      Button::new("status-shortcuts")
        .custom(status_variant())
        .xsmall()
        .icon(Icon::empty().path("icons/keyboard.svg"))
        .tooltip("Keyboard shortcuts")
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowShortcuts), cx)),
    )
  }

  /// The button that shows the current branch and opens the branch menu (see `render_branch_menu`).
  pub(super) fn render_branch_picker(&self, current: &str, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity();
    let theme = cx.theme().clone();
    let palette = colors(cx);
    // While a switch runs the button is what the Fetch button is while it fetches: a loader for the icon, the work as the title and
    // its step under it, and no clicks.
    let switching = self.switching_branch.clone();
    let current = SharedString::from(current.to_string());
    let open = self.branch_menu_open;
    Button::new("branch-trigger")
      .custom(ButtonCustomVariant::new(cx).color(palette.rail).foreground(palette.text).hover(palette.hover).active(palette.hover))
      .selected(open)
      .disabled(switching.is_some())
      .cursor_pointer()
      .border_0()
      .h_full()
      .w_48()
      .rounded_none()
      .child(
        h_flex()
          .w_full()
          .gap_2()
          .items_center()
          .child(if switching.is_some() {
            Spinner::new().small().into_any_element()
          } else {
            Icon::empty().path("icons/git-branch.svg").size_5().text_color(theme.muted_foreground).into_any_element()
          })
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .items_start()
              .child(match &switching {
                Some(target) => Label::new(format!("Switching to {target}"))
                  .font_weight(FontWeight::SEMIBOLD)
                  .max_w_full()
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis(),
                None => Label::new("Current branch").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground),
              })
              .child(match &switching {
                Some(_) => Label::new("Checking out…").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground),
                None => {
                  Label::new(current.clone()).font_weight(FontWeight::SEMIBOLD).max_w_full().overflow_hidden().whitespace_nowrap().text_ellipsis()
                }
              }),
          )
          .child(Icon::new(IconName::ChevronDown).size_4().text_color(theme.muted_foreground)),
      )
      .tooltip("Switch branch")
      .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.set_branch_menu(!open, window, cx)))
  }

  /// The branch menu: the branches in sections (favorites, default, recent, others), and the pull requests when a connected
  /// account serves the repository. It floats over the window like the project menu, rounded, right under the branch button's slot
  /// in the Git bar; a click outside it, or Escape, closes it. It belongs to no popover, so nothing else decides where it goes: the
  /// position comes from the slot's measured bounds.
  pub(super) fn render_branch_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !self.branch_menu_open {
      return None;
    }
    let workspace = cx.entity();
    let current = SharedString::from(self.git.as_ref()?.branch.to_string());
    let root = self.projects.active.as_ref()?;
    let slot = self.branch_trigger_bounds.get();
    let theme = cx.theme().clone();
    let panel = {
      let theme = cx.theme().clone();
      let palette = colors(cx);
      let (filter, query, branches, tab, hosted, state, starred) = {
        let this = self;
        let starred: Vec<String> = this.projects.active.as_ref().map(|path| this.projects.favorite_branches(path).to_vec()).unwrap_or_default();
        (
          this.branch_filter.clone(),
          this.branch_filter.read(cx).value().to_string(),
          this.branches.clone(),
          this.branch_tab,
          this.hosted_remote(cx).map(|(_, repository)| repository.full_name()),
          this.pull_requests.clone(),
          starred,
        )
      };
      // A floating menu like the project menu: it fits its content up to a cap, and never runs past the window's bottom edge.
      let menu_height = (window.viewport_size().height - slot.bottom() - BAR_BORDER - MENU_GAP * 2.).max(MENU_LIST_MAX_HEIGHT);
      let lowered = query.trim().to_lowercase();
      let tab = if hosted.is_some() { tab } else { BranchTab::Branches };

      // The tabs: Branches, and Pull Requests when a connected account serves the repository.
      let count = match &state {
        PullRequests::Loaded(found) if !found.items.is_empty() => format!(" ({}{})", found.items.len(), if found.next.is_some() { "+" } else { "" }),
        _ => String::new(),
      };
      let tabs = hosted.as_ref().map(|_| {
        let workspace = workspace.clone();
        TabBar::new("branch-menu-tabs")
          .underline()
          .selected_index(usize::from(tab == BranchTab::PullRequests))
          .on_click(move |index: &usize, window, cx| {
            let tab = if *index == 1 { BranchTab::PullRequests } else { BranchTab::Branches };
            workspace.update(cx, |this, cx| this.set_branch_tab(tab, window, cx));
          })
          .children([Tab::new().cursor_pointer().label("Branches"), Tab::new().cursor_pointer().label(format!("Pull Requests{count}"))])
      });

      // The list takes what the header and the tabs leave of the cap.
      let list_height = (menu_height - px(64.)).min(BRANCH_LIST_MAX_HEIGHT);
      let body = match tab {
        BranchTab::Branches => {
          // Sections: the default branch, the starred branches, the five most recently changed, then the rest.
          let visible: Vec<ws_git::BranchEntry> =
            branches.into_iter().filter(|entry| lowered.is_empty() || entry.name.to_lowercase().contains(&lowered)).collect();
          // The default branch is always the first section, even when it is starred.
          let (defaults, rest): (Vec<_>, Vec<_>) = visible.into_iter().partition(|entry| entry.default);
          let (favorites, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|entry| starred.contains(&entry.name));
          let mut newest: Vec<&ws_git::BranchEntry> = rest.iter().collect();
          newest.sort_by_key(|entry| std::cmp::Reverse(entry.time));
          let recent_names: Vec<String> = newest.into_iter().take(RECENT_BRANCHES).map(|entry| entry.name.clone()).collect();
          let (mut recent, mut others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|entry| recent_names.contains(&entry.name));
          // The newest first, in the recent branches and among the others; a branch with no known time goes last.
          recent.sort_by_key(|entry| std::cmp::Reverse(entry.time));
          others.sort_by_key(|entry| std::cmp::Reverse(entry.time));
          let make_row = |entry: &ws_git::BranchEntry| -> AnyElement {
            let ws_git::BranchEntry { name, remote, time, default, .. } = entry.clone();
            let favorite = starred.contains(&name);
            let selected = name == current.as_ref() && remote.is_none();
            let workspace = workspace.clone();
            let menu_workspace = workspace.clone();
            let (menu_name, menu_remote) = (name.clone(), remote.clone());
            let rebase = history_edit::RewriteHistory {
              root: root.clone(),
              rewrite: history_edit::Rewrite::Rebase { branch: name.clone(), remote: remote.clone() },
            };
            let focus = self.focus_handle.clone();
            h_flex()
              .id(SharedString::from(format!("branch-{name}")))
              .test_support()
              .min_h_8()
              .gap_2()
              .px_3()
              .py_0p5()
              .items_center()
              .cursor_pointer()
              .when(selected, |row| row.bg(palette.selected))
              .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
              // The default branch has a fixed position at the top of this picker.
              .when(!default, |row| row.child(branch_favorite_button(&name, favorite, cx)))
              .child(Label::new(name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
              // When work last landed on the branch: its latest commit.
              .when_some(time, |row, time| {
                row.child(Label::new(ago_short(time)).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).flex_none())
              })
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.switch_branch(name.clone(), window, cx)))
              .context_menu(move |menu, _, _| {
                let focus = focus.clone();
                let rebase = rebase.clone();
                let (rename_workspace, rename_name) = (menu_workspace.clone(), menu_name.clone());
                let (delete_workspace, delete_name, delete_remote) = (menu_workspace.clone(), menu_name.clone(), menu_remote.clone());
                menu
                  .item(
                    PopupMenuItem::new("Rebase Current Branch onto This…")
                      .disabled(selected)
                      .on_click(move |_, window, cx| focus.dispatch_action(&rebase, window, cx)),
                  )
                  .item(
                    PopupMenuItem::new("Rename…")
                      .icon(Icon::empty().path("icons/pencil.svg"))
                      .disabled(menu_remote.is_some())
                      .on_click(move |_, window, cx| rename_workspace.update(cx, |this, cx| this.rename_branch(rename_name.clone(), window, cx))),
                  )
                  .separator()
                  .item(PopupMenuItem::new("Delete…").icon(Icon::empty().path("icons/trash.svg")).on_click(move |_, window, cx| {
                    delete_workspace.update(cx, |this, cx| this.confirm_delete_branch(delete_name.clone(), delete_remote.clone(), window, cx))
                  }))
              })
              .into_any_element()
          };
          let mut rows: Vec<AnyElement> = Vec::new();
          // The default branch is the first row and needs no heading; it gets room above it instead, as the last row has below.
          let starts_with_row = !defaults.is_empty();
          let sections = [(None, defaults), (Some("Favorites"), favorites), (Some("Recent Branches"), recent), (Some("Other Branches"), others)];
          for (label, entries) in sections {
            if entries.is_empty() {
              continue;
            }
            if let Some(label) = label {
              rows.push(
                Label::new(label)
                  .px_3()
                  .pt_2()
                  .text_size(FONT_SIZE_SM)
                  .font_weight(FontWeight::SEMIBOLD)
                  .text_color(theme.muted_foreground)
                  .into_any_element(),
              );
            }
            rows.extend(entries.iter().map(&make_row));
          }
          let new_branch = {
            let (workspace, suggestion) = (workspace.clone(), query.trim().to_string());
            Button::new("branch-create")
              .outline()
              .label("New Branch")
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.new_branch(suggestion.clone(), window, cx)))
          };
          v_flex()
            .min_h_0()
            .child(
              h_flex()
                .flex_none()
                .gap_2()
                .items_center()
                .p_3()
                .pb_1()
                .border_b_1()
                .border_color(palette.border)
                .child(div().flex_1().child(crate::components::soft_input(&filter, cx)))
                .child(new_branch)
                .when(self.settings.read(cx).preferences.worktrees, |row| {
                  let focus = self.focus_handle.clone();
                  row.child(
                    Button::new("branch-worktrees")
                      .outline()
                      .label("Worktrees")
                      .on_click(move |_, window, cx| focus.dispatch_action(&crate::ShowWorktrees, window, cx)),
                  )
                }),
            )
            // Let the Kit draw the scrollbar inside the list when the rows overflow.
            .child(
              div().id("branch-list").max_h(list_height).overflow_y_scrollbar().child(
                v_flex()
                  .pb_3()
                  .when(starts_with_row, |list| list.pt_3())
                  .when(rows.is_empty(), |list| list.child(Label::new("No matching branches").px_2().py_1().text_color(theme.muted_foreground)))
                  .children(rows),
              ),
            )
            .into_any_element()
        }
        BranchTab::PullRequests => {
          let refresh = {
            let workspace = workspace.clone();
            Button::new("pull-requests-refresh")
              .outline()
              .icon(Icon::empty().path("icons/refresh-cw.svg"))
              .tooltip("Refresh")
              .on_click(move |_, _, cx| workspace.update(cx, |this, cx| this.load_pull_requests(true, cx)))
          };
          // Keep the next-page action visible even when none of the loaded rows matches the filter.
          let footer = match &state {
            PullRequests::Loaded(listing) => {
              let workspace = workspace.clone();
              Some(crate::hosting_listing::listing_footer(
                listing.next.is_some(),
                self.pr_task.is_some(),
                listing.error.clone().or_else(|| listing.status.clone()),
                cx,
                move |_, _, cx| workspace.update(cx, |this, cx| this.load_more_pull_requests(cx)),
              ))
            }
            _ => None,
          };
          let list = match state {
            PullRequests::Idle | PullRequests::Loading => h_flex()
              .gap_2()
              .p_3()
              .items_center()
              .justify_center()
              .child(Spinner::new().small())
              .child(Label::new("Loading pull requests…").text_color(theme.muted_foreground))
              .into_any_element(),
            PullRequests::Failed(message) => Label::new(message).p_2().text_color(theme.danger).into_any_element(),
            PullRequests::Loaded(found) => {
              let shown: Vec<_> = found
                .items
                .iter()
                .filter(|request| {
                  lowered.is_empty()
                    || request.title.to_lowercase().contains(&lowered)
                    || request.author.to_lowercase().contains(&lowered)
                    || format!("#{}", request.number).contains(&lowered)
                })
                .cloned()
                .collect();
              if found.items.is_empty() && found.next.is_none() {
                Label::new("No open pull requests").px_2().py_3().text_center().text_color(theme.muted_foreground).into_any_element()
              } else if shown.is_empty() {
                Label::new("No matching pull requests in loaded results").px_2().py_1().text_color(theme.muted_foreground).into_any_element()
              } else {
                Self::scrolling_list(
                  div().id("pull-request-list").max_h(menu_height).overflow_y_scroll().track_scroll(&self.branch_scroll).child(v_flex().children(
                    shown.into_iter().map(|request| {
                      let url = request.url.clone();
                      v_flex()
                        .id(SharedString::from(format!("pull-request-{}", request.url)))
                        .px_3()
                        .py_1()
                        .cursor_pointer()
                        .hover(|row| row.bg(palette.hover))
                        .child(
                          Label::new(if request.draft { format!("{} (draft)", request.title) } else { request.title.clone() })
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                        )
                        .child(
                          Label::new(format!("#{} · {} · {} → {}", request.number, request.author, request.source, request.target))
                            .text_size(FONT_SIZE_SM)
                            .text_color(theme.muted_foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                        )
                        .on_click(move |_, _, cx| cx.open_url(&url))
                    }),
                  )),
                  &self.branch_scroll,
                  "branch-scrollbar",
                  &workspace,
                  cx,
                )
                .into_any_element()
              }
            }
          };
          let create = {
            let workspace = workspace.clone();
            Button::new("pull-request-create")
              .outline()
              .w_full()
              .icon(Icon::empty().path("icons/git-pull-request-create.svg"))
              .label("Create pull request…")
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.open_pull_request_form(window, cx)))
          };
          v_flex()
            .gap_2()
            .child(h_flex().gap_2().items_center().px_3().child(div().flex_1().child(crate::components::soft_input(&filter, cx))).child(refresh))
            .child(div().child(list))
            .children(footer.map(|footer| div().px_3().child(footer)))
            .child(div().h_px().bg(palette.border))
            .child(div().px_3().pb_3().child(create))
            .into_any_element()
        }
      };
      v_flex().w(MENU_WIDTH).max_h(menu_height).gap_1().children(tabs.map(|tabs| div().px_3().pt_3().child(tabs))).child(body)
    };
    Some(
      deferred(
        div()
          .absolute()
          .inset_0()
          .occlude()
          .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.set_branch_menu(false, window, cx)))
          .child(
            div()
              .id("branch-menu")
              .occlude()
              .absolute()
              .left(slot.left())
              .top(slot.bottom() + BAR_BORDER + MENU_GAP)
              .bg(theme.popover)
              .border_1()
              .border_color(theme.border)
              .rounded_lg()
              .shadow_lg()
              .overflow_hidden()
              .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
              .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                  this.set_branch_menu(false, window, cx);
                  cx.stop_propagation();
                }
              }))
              .child(panel),
          ),
      )
      .with_priority(1)
      .into_any_element(),
    )
  }

  /// The project menu at the top of the project rail, grouped by category and filtered by typing, with a way to add a project.
  pub(super) fn render_repository_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity();
    // Fill the folder glyph while the popover is open and keep its button background transparent.
    let trigger = project_bar_button("repository-trigger", false, cx)
      .when(self.projects_menu_open, |button| {
        let clear = gpui_kit::transparent_black();
        button.custom(ButtonCustomVariant::new(cx).color(clear).foreground(colors(cx).text).hover(clear).active(clear))
      })
      .tooltip("Projects")
      .w_10()
      .h_10()
      .rounded_none()
      .child(Icon::empty().size_5().map(|icon| if self.projects_menu_open { icon.data(FILLED_FOLDER_ICON) } else { icon.path("icons/folder.svg") }));
    Popover::new("repository-menu")
      .p_0()
      .overflow_hidden()
      .anchor(Anchor::TopLeft)
      .open(self.projects_menu_open)
      .on_open_change({
        let workspace = workspace.clone();
        move |open, window, cx| workspace.update(cx, |this, cx| this.set_projects_menu(*open, window, cx))
      })
      .trigger(trigger)
      .content(move |_, _, cx| {
        let theme = cx.theme().clone();
        let (filter, query, list, statuses, scroll) = {
          let this = workspace.read(cx);
          (
            this.project_filter.clone(),
            this.project_filter.read(cx).value().to_lowercase(),
            this.projects.clone(),
            this.project_status.clone(),
            this.projects_menu_scroll.clone(),
          )
        };
        let active = list.active.clone();
        let matches = |project: &&Project| query.is_empty() || project.name().to_lowercase().contains(&query);
        // The starred projects come first, and are not listed again under their category.
        let mut groups: Vec<(SharedString, Vec<&Project>)> = vec![(SharedString::from("Favorites"), list.favorites().filter(matches).collect())];
        groups.extend(list.categories.iter().enumerate().map(|(index, category)| {
          (
            SharedString::from(category_label(index, category)),
            list.projects_in(Some(&category.id)).filter(|project| !project.favorite).filter(matches).collect(),
          )
        }));
        groups.push((SharedString::from("No category"), list.projects_in(None).filter(|project| !project.favorite).filter(matches).collect()));
        groups.retain(|(_, projects)| !projects.is_empty());
        let named = groups.len() > 1 || !list.categories.is_empty() || list.favorites().next().is_some();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (label, projects) in groups {
          if named {
            rows.push(
              Label::new(label)
                .px_3()
                .pt_2()
                .text_size(FONT_SIZE_SM)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .into_any_element(),
            );
          }
          rows.extend(
            projects
              .into_iter()
              .map(|project| project_list_row(&workspace, project, active.as_ref() == Some(&project.path), statuses.get(&project.path), cx)),
          );
        }
        let add = {
          let workspace = workspace.clone();
          Button::new("repository-add").outline().label("Add").icon(IconName::Plus).on_click(move |_, window, cx| {
            workspace.update(cx, |this, cx| {
              this.projects_menu_open = false;
              cx.notify();
            });
            window.dispatch_action(Box::new(AddProject), cx);
          })
        };
        // Sorting, grouping and renaming projects is done in Settings → Projects.
        let sort = {
          let workspace = workspace.clone();
          Button::new("repository-sort")
            .outline()
            .icon(Icon::empty().path("icons/arrow-up-down.svg"))
            .tooltip("Sort and group the projects (Settings → Projects)")
            .on_click(move |_, window, cx| {
              workspace.update(cx, |this, cx| {
                this.projects_menu_open = false;
                this.open_settings_page("Projects", window, cx);
              })
            })
        };
        // Use the same theme background behind the project controls and the list.
        v_flex()
          .w(PROJECT_MENU_WIDTH)
          .bg(colors(cx).background)
          .child(
            h_flex()
              .flex_none()
              .gap_2()
              .items_center()
              .p_3()
              .pb_1()
              .border_b_1()
              .border_color(colors(cx).border)
              .child(div().flex_1().child(crate::components::soft_input(&filter, cx)))
              .child(add)
              .child(sort),
          )
          // Overlay the Kit scrollbar and keep the handle so reopening starts at the top.
          .child(
            div()
              .relative()
              .child(
                div().id("repository-list").max_h(MENU_LIST_MAX_HEIGHT).overflow_y_scroll().track_scroll(&scroll).child(
                  v_flex()
                    .pb_3()
                    .when(!named, |list| list.pt_3())
                    .when(rows.is_empty(), |list| list.child(Label::new("No matching projects").px_3().py_1().text_color(theme.muted_foreground)))
                    .children(rows),
                ),
              )
              .vertical_scrollbar(&scroll),
          )
      })
  }
}
