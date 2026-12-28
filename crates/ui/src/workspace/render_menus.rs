//! Status bar, branch picker and repository switcher.

use super::*;
use crate::components::KeyboardStop as _;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use gpui_kit::ExternalPaths;

impl Workspace {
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

  /// The branch menu: the branches in sections (favorites, default, recent, others), and the pull requests when a connected
  /// account serves the repository. It floats over the window like the project menu, rounded, right under the branch button's slot
  /// in the Git bar, or by the one under a new conversation's message box, on the side with more room; a click outside it, or Escape, closes it. It belongs to no popover, so nothing else decides where it goes: the
  /// position comes from the slot's measured bounds.
  pub(super) fn render_branch_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !self.branch_menu_open {
      return None;
    }
    let workspace = cx.entity();
    let current = SharedString::from(self.git.as_ref()?.branch.to_string());
    let root = self.projects.active.as_ref()?;
    let slot = if self.branch_menu_at_composer { self.composer_branch_bounds.get() } else { self.branch_trigger_bounds.get() };
    // The composer's button can sit low in the window, where a menu hanging under it would have no room.
    let viewport = window.viewport_size().height;
    let (room_above, room_below) = (slot.top(), viewport - slot.bottom() - BAR_BORDER);
    let above = self.branch_menu_at_composer && room_above > room_below;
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
      let menu_height = (if above { room_above } else { room_below } - MENU_GAP * 2.).max(MENU_LIST_MAX_HEIGHT);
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
          .children([
            Tab::new().cursor_pointer().label(tr("renderMenusBranches")),
            Tab::new().cursor_pointer().label(trf("menusPullRequestsCount", &[&count])),
          ])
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
            let ws_git::BranchEntry { name, remote, time, default, gone } = entry.clone();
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
              .keyboard_row(cx)
              .aria_label(name.clone())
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
              // The default branch is marked with a house, where the others have a star, so that it stands out at the top of the list.
              .when(default, |row| {
                row.child(
                  div()
                    .size_6()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::empty().path("icons/house.svg").size_4().text_color(palette.accent)),
                )
              })
              .child(Label::new(name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
              // When work last landed on the branch: its latest commit.
              .when_some(time, |row, time| {
                row.child(Label::new(ago_short(time)).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).flex_none())
              })
              // A branch kept after its remote one was removed may hold the only copy of its work: say so and offer to delete it.
              .when(gone, |row| {
                let (workspace, name) = (menu_workspace.clone(), menu_name.clone());
                row.child(Label::new(tr("renderMenusRemoteGone")).text_size(FONT_SIZE_SM).text_color(theme.warning).flex_none()).child(
                  Button::new(SharedString::from(format!("branch-gone-delete-{name}")))
                    .ghost()
                    .xsmall()
                    .icon(Icon::empty().path("icons/trash.svg"))
                    .tooltip(tr("menusDeleteBranch"))
                    .on_click(move |_, window, cx| {
                      // The row's own click would switch to the branch.
                      cx.stop_propagation();
                      workspace.update(cx, |this, cx| this.confirm_delete_branch(name.clone(), None, window, cx))
                    }),
                )
              })
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.switch_branch(name.clone(), window, cx)))
              .native_context_menu(
                move |menu, _, _| {
                  let focus = focus.clone();
                  let rebase = rebase.clone();
                  let (rename_workspace, rename_name) = (menu_workspace.clone(), menu_name.clone());
                  let (delete_workspace, delete_name, delete_remote) = (menu_workspace.clone(), menu_name.clone(), menu_remote.clone());
                  menu
                    .item(
                      PopupMenuItem::new(tr("menusRebaseCurrent"))
                        .disabled(selected)
                        .on_click(move |_, window, cx| focus.dispatch_action(&rebase, window, cx)),
                    )
                    .item(
                      PopupMenuItem::new(tr("commonRenameEllipsis"))
                        .icon(Icon::empty().path("icons/pencil.svg"))
                        .disabled(menu_remote.is_some())
                        .on_click(move |_, window, cx| rename_workspace.update(cx, |this, cx| this.rename_branch(rename_name.clone(), window, cx))),
                    )
                    .separator()
                    .item(PopupMenuItem::new(tr("commonDeleteEllipsis")).icon(Icon::empty().path("icons/trash.svg")).on_click(
                      move |_, window, cx| {
                        delete_workspace.update(cx, |this, cx| this.confirm_delete_branch(delete_name.clone(), delete_remote.clone(), window, cx))
                      },
                    ))
                },
                cx,
              )
              .into_any_element()
          };
          let mut rows: Vec<AnyElement> = Vec::new();
          // The default branch is the first row and needs no heading; it gets room above it instead, as the last row has below.
          let starts_with_row = !defaults.is_empty();
          let sections = [
            (None, defaults),
            (Some(tr("commonFavorites")), favorites),
            (Some(tr("commonRecentBranches")), recent),
            (Some(tr("commonOtherBranches")), others),
          ];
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
              .label(tr("renderMenusNewBranch"))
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
                .child(div().flex_1().child(crate::components::soft_input(&filter, cx)))
                .child(new_branch),
            )
            // Let the Kit draw the scrollbar inside the list when the rows overflow.
            .child(
              div().id("branch-list").max_h(list_height).overflow_y_scrollbar().child(
                v_flex()
                  .pb_3()
                  .when(starts_with_row, |list| list.pt_3())
                  .when(rows.is_empty(), |list| list.child(Label::new(tr("commonNoMatching")).px_2().py_1().text_color(theme.muted_foreground)))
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
              .icon(Icon::empty().path("icons/rotate-cw.svg"))
              .tooltip(tr("commonRefresh"))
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
              .child(Label::new(tr("menusLoadingPull")).text_color(theme.muted_foreground))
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
                Label::new(tr("menusNoOpenPull")).px_2().py_3().text_center().text_color(theme.muted_foreground).into_any_element()
              } else if shown.is_empty() {
                Label::new(tr("menusNoMatchingPull")).px_2().py_1().text_color(theme.muted_foreground).into_any_element()
              } else {
                Self::scrolling_list(
                  div().id("pull-request-list").max_h(menu_height).overflow_y_scroll().track_scroll(&self.branch_scroll).child(v_flex().children(
                    shown.into_iter().map(|request| {
                      let url = request.url.clone();
                      v_flex()
                        .id(SharedString::from(format!("pull-request-{}", request.url)))
                        .keyboard_row(cx)
                        .aria_label(request.title.clone())
                        .px_3()
                        .py_1()
                        .cursor_pointer()
                        .hover(|row| row.bg(palette.hover))
                        .child(
                          Label::new(if request.draft { trf("renderMenusDraft", &[&request.title]) } else { request.title.clone() })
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
              .label(tr("menusCreatePullRequest"))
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
          // A file dragged in from another app closes the menu: this layer covers the window, so the message box under it could not
          // take the drop. The drag is heard wherever the pointer is, before anything is released.
          .on_drag_move(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, window, cx| this.set_branch_menu(false, window, cx)))
          .child(
            div()
              .id("branch-menu")
              .occlude()
              .absolute()
              .left(slot.left())
              .map(|menu| match above {
                true => menu.bottom(viewport - slot.top() + MENU_GAP),
                false => menu.top(slot.bottom() + BAR_BORDER + MENU_GAP),
              })
              .bg(colors(cx).background)
              .border_1()
              .border_color(theme.border)
              .rounded_md()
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
}
