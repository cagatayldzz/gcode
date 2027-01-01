//! Status bar, branch picker and repository switcher.

use super::*;
use crate::components::KeyboardStop as _;
use crate::menu::MenuOnRightClick as _;
use crate::strings::tr;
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

  /// The branch menu: a search field, the New Branch button and the branches in sections (favorites, default, recent, others). It floats over the window like the project menu, rounded, right under the branch button's slot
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
      let pinned: Vec<String> = self.projects.active.as_ref().map(|path| self.projects.pinned_branches(path).to_vec()).unwrap_or_default();
      let (filter, query, branches, starred) = {
        let this = self;
        let starred: Vec<String> = this.projects.active.as_ref().map(|path| this.projects.favorite_branches(path).to_vec()).unwrap_or_default();
        (this.branch_filter.clone(), this.branch_filter.read(cx).value().to_string(), this.branches.clone(), starred)
      };
      // A floating menu like the project menu: it fits its content up to a cap, and never runs past the window's bottom edge.
      let menu_height = (if above { room_above } else { room_below } - MENU_GAP * 2.).max(MENU_LIST_MAX_HEIGHT);
      let lowered = query.trim().to_lowercase();
      // The list takes what the search row leaves of the cap.
      let list_height = (menu_height - px(64.)).min(BRANCH_LIST_MAX_HEIGHT);
      let visible: Vec<ws_git::BranchEntry> =
        branches.into_iter().filter(|entry| lowered.is_empty() || entry.name.to_lowercase().contains(&lowered)).collect();
      let sections = branch_sections(visible, &pinned, &starred);
      let make_row = |entry: &ws_git::BranchEntry| -> AnyElement {
        let ws_git::BranchEntry { name, remote, time, default, gone } = entry.clone();
        let favorite = starred.contains(&name);
        let is_pinned = pinned.contains(&name);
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
          .when(!default, |row| {
            let (workspace, branch) = (menu_workspace.clone(), name.clone());
            row.child(branch_favorite_button(&name, favorite, cx, move |_, _, cx| {
              workspace.update(cx, |this, cx| this.toggle_favorite_branch(&branch, cx))
            }))
          })
          // The default branch is marked with a house, where the others have a star, so that it stands out at the top of the list.
          .when(default, |row| row.child(branch_home_mark(cx)))
          .child(Label::new(name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
          .when(is_pinned && !default, |row| row.child(branch_pin_mark(cx)))
          // When work last landed on the branch: its latest commit.
          .when_some(time, |row, time| row.child(Label::new(ago_short(time)).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).flex_none()))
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
              // The default branch is first anyway.
              let (pin_workspace, pin_name) = (menu_workspace.clone(), menu_name.clone());
              menu
                .when(!default, |menu| {
                  let label = if is_pinned { tr("commonUnpin") } else { tr("commonPin") };
                  menu.item(
                    PopupMenuItem::new(label)
                      .icon(Icon::empty().path("icons/pin.svg"))
                      .on_click(move |_, _, cx| pin_workspace.update(cx, |this, cx| this.toggle_pinned_branch(&pin_name, cx))),
                  )
                })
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
                .item(PopupMenuItem::new(tr("commonDeleteEllipsis")).icon(Icon::empty().path("icons/trash.svg")).on_click(move |_, window, cx| {
                  delete_workspace.update(cx, |this, cx| this.confirm_delete_branch(delete_name.clone(), delete_remote.clone(), window, cx))
                }))
            },
            cx,
          )
          .into_any_element()
      };
      let mut rows: Vec<AnyElement> = Vec::new();
      // The default branch is the first row and needs no heading; it gets room above it instead, as the last row has below.
      let starts_with_row = !sections[0].1.is_empty();
      for (label, entries) in sections {
        if entries.is_empty() {
          continue;
        }
        if let Some(label) = label {
          rows.push(branch_section_label(label, cx).px_3().pt_2().into_any_element());
        }
        rows.extend(entries.iter().map(&make_row));
      }
      let new_branch = {
        let (workspace, suggestion) = (workspace.clone(), query.trim().to_string());
        Button::new("branch-create")
          .ghost()
          .xsmall()
          .label(tr("renderMenusNewBranch"))
          .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.new_branch(suggestion.clone(), window, cx)))
      };
      v_flex()
        .w(MENU_WIDTH)
        .max_h(menu_height)
        .min_h_0()
        // The same search row as the project menu's and the thread column's, with creating at its end.
        .child(crate::components::search_row(&filter, cx).child(new_branch))
        // A strip that stays visible while the rows overflow, so that it is clear there are more branches below.
        .child(Self::scrolling_list(
          div().id("branch-list").max_h(list_height).overflow_y_scroll().track_scroll(&self.branch_scroll).child(
            v_flex()
              .pb_3()
              .when(starts_with_row, |list| list.pt_3())
              .when(rows.is_empty(), |list| list.child(Label::new(tr("commonNoMatching")).px_2().py_1().text_color(theme.muted_foreground)))
              .children(rows),
          ),
          &self.branch_scroll,
          "branch-list-scrollbar",
          &workspace,
          cx,
        ))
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
