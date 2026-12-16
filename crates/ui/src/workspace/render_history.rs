//! The commit history list and the branch compare views.

use super::*;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::menu::PopupMenuItem;

/// How far an avatar of a commit's co-author reaches over the one before it.
const AVATAR_OVERLAP: Rems = rems(-0.4);

impl Workspace {
  /// The commits of the open project, newest first: the subject, who made it and when, the tags on it, and an arrow while the
  /// remote does not have it yet. Choosing one shows it in the main area.
  pub(super) fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let body = if self.compare_open {
      self.render_compare_choices(cx)
    } else if let Some(view) = &self.compare {
      self.render_compare(view, cx)
    } else if self.switching_branch.is_some() {
      // What the list holds belongs to the branch that is being left: a skeleton stands in until the new branch's commits are read.
      crate::components::skeleton_list(10)
    } else if self.history_loading {
      let muted = cx.theme().muted_foreground;
      h_flex()
        .gap_2()
        .px_3()
        .py_2()
        .items_center()
        .child(Spinner::new().small())
        .child(Label::new("Loading commits…").text_color(muted))
        .into_any_element()
    } else if let (Some(error), true) = (&self.history_error, self.history.is_empty()) {
      let muted = cx.theme().muted_foreground;
      v_flex()
        .gap_1()
        .px_3()
        .py_2()
        .child(Label::new("The commits could not be read").text_color(muted))
        .child(Label::new(error.clone()).text_xs().text_color(muted))
        .child(
          Button::new("history-reload")
            .ghost()
            .small()
            .icon(Icon::new(IconName::Redo))
            .label("Reload")
            .on_click(cx.listener(|this, _, _, cx| this.load_history(cx))),
        )
        .into_any_element()
    } else {
      self.commit_list(&self.history, true, cx)
    };
    v_flex()
      .flex_1()
      .min_h_0()
      .child(div().flex_none().px_3().pb_2().border_b_1().border_color(colors(cx).border).child(self.render_compare_field(cx)))
      .child(v_flex().flex_1().min_h_0().child(body))
  }

  /// A list of commits: the subject, who made it and when, the tags on it, and an arrow while the remote does not have it yet.
  /// With `paged` the next page of the History view is loaded when the list is scrolled to its end.
  pub(super) fn commit_list(&self, commits: &[CommitInfo], paged: bool, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    if commits.is_empty() {
      return Label::new(if paged { "No commits yet" } else { "No commits" }).px_2().py_2().text_color(theme.muted_foreground).into_any_element();
    }
    let workspace = cx.entity();
    let tip = self.history.first().map(|commit| commit.id.clone());
    let git_branch = self.git.as_ref().map(|git| git.branch.clone()).unwrap_or_default();
    let rows = commits.iter().map(|commit| {
      let id = commit.id.clone();
      let selected = self.selected_commit.as_deref() == Some(commit.id.as_str());
      // Only the last commit, and only while the remote does not have it, can be undone.
      let undoable = tip.as_deref() == Some(commit.id.as_str()) && commit.unpushed;
      let (menu_workspace, menu_id) = (workspace.clone(), commit.id.clone());
      let menu_tags = commit.tags.clone();
      let bookmarked = self.projects.active.as_ref().is_some_and(|root| self.projects.bookmarks(root).contains(&commit.id));
      let (menu_root, menu_current) = (self.projects.active.clone().unwrap_or_default(), git_branch.clone());
      // Only the first letter of a name: the avatar takes two letters from a name of several words. The co-authors follow the author.
      let names: Vec<&str> = std::iter::once(commit.author.as_str()).chain(commit.co_authors.iter().map(|(name, _)| name.as_str())).collect();
      // The avatars overlap, each one ringed in the color of the row, as in GitHub Desktop.
      let ring = if selected { palette.selected } else { palette.background };
      let avatars: Vec<Div> = names
        .iter()
        .enumerate()
        .map(|(position, name)| {
          let initial: SharedString = name.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>().into();
          div()
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(ring)
            .when(position > 0, |avatar| avatar.ml(AVATAR_OVERLAP))
            .child(Avatar::new().name(initial).xsmall())
        })
        .collect();
      // Share the row frame with Search so the two sidebar lists have the same dividers and alignment.
      crate::components::sidebar_list_row(&palette)
        .id(SharedString::from(format!("commit-{}", commit.id)))
        .gap_2()
        .py_1p5()
        .items_center()
        .when(selected, |row| row.bg(palette.selected))
        .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(Label::new(commit.summary.clone()).font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(
              h_flex().gap_1p5().items_center().child(h_flex().flex_none().items_center().children(avatars)).child(
                Label::new(format!("{} · {}", names.join(", "), ago_long(commit.time)))
                  .text_size(FONT_SIZE_SM)
                  .text_color(theme.muted_foreground)
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis(),
              ),
            ),
        )
        .children(
          commit
            .tags
            .iter()
            .take(2)
            .map(|tag| div().px_1p5().rounded_md().bg(palette.hover).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(tag.clone())),
        )
        .when(commit.unpushed, |row| {
          row.child(
            div()
              .id(SharedString::from(format!("unpushed-{}", commit.id)))
              .size_5()
              .flex()
              .flex_none()
              .items_center()
              .justify_center()
              .rounded_full()
              .bg(palette.hover)
              .tooltip(|window, cx| Tooltip::new("Not pushed yet").build(window, cx))
              .child(Icon::empty().path("icons/arrow-up.svg").size_4().text_color(theme.muted_foreground)),
          )
        })
        .on_click(cx.listener(move |this, _, _, cx| this.select_commit(id.clone(), cx)))
        .context_menu(move |menu, window, cx| {
          let (reset_id, reset_root) = (menu_id.clone(), menu_root.clone());
          let sequence = history_edit::EditCommitSequence { root: menu_root.clone(), selected: menu_id.clone() };
          let sequence_focus = menu_workspace.read(cx).focus_handle.clone();
          let reset_focus = menu_workspace.read(cx).focus_handle.clone();
          let (undo_workspace, undo_id) = (menu_workspace.clone(), menu_id.clone());
          let (tag_workspace, tag_id) = (menu_workspace.clone(), menu_id.clone());
          let copy_id = menu_id.clone();
          let (patch_workspace, patch_id) = (menu_workspace.clone(), menu_id.clone());
          let (bookmark_workspace, bookmark_id, bookmark_root) = (menu_workspace.clone(), menu_id.clone(), menu_root.clone());
          let (tags_workspace, tags) = (menu_workspace.clone(), menu_tags.clone());
          let (revert_workspace, revert_id) = (menu_workspace.clone(), menu_id.clone());
          let (branch_workspace, branch_id) = (menu_workspace.clone(), menu_id.clone());
          let (pick_workspace, pick_id, pick_root, pick_current) = (menu_workspace.clone(), menu_id.clone(), menu_root.clone(), menu_current.clone());
          menu
            .item(
              PopupMenuItem::new("Revert Changes in Commit…")
                .icon(Icon::empty().path("icons/undo-2.svg"))
                .on_click(move |_, window, cx| revert_workspace.update(cx, |this, cx| this.confirm_revert_commit(revert_id.clone(), window, cx))),
            )
            .item(
              PopupMenuItem::new("Create Branch from Commit…")
                .icon(Icon::empty().path("icons/git-branch.svg"))
                .on_click(move |_, window, cx| branch_workspace.update(cx, |this, cx| this.branch_from_commit(branch_id.clone(), window, cx))),
            )
            .submenu("Cherry-pick Commit to", window, cx, move |submenu, _, _| {
              let branches = ws_git::branch_entries(&pick_root).unwrap_or_default();
              branches.into_iter().filter(|entry| entry.remote.is_none() && entry.name != pick_current).fold(submenu, |submenu, entry| {
                let (workspace, id, branch) = (pick_workspace.clone(), pick_id.clone(), entry.name.clone());
                submenu.item(
                  PopupMenuItem::new(entry.name)
                    .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.cherry_pick_commit(id.clone(), branch.clone(), window, cx))),
                )
              })
            })
            .item(PopupMenuItem::new("Reorder or Squash Commits from Here…").on_click(move |_, window, cx| {
              sequence_focus.dispatch_action(&sequence, window, cx);
            }))
            .submenu("Reset to This Commit", window, cx, move |submenu, _, _| {
              use ws_git::ResetMode::{Hard, Mixed, Soft};
              [("Soft Reset…", Soft), ("Mixed Reset…", Mixed), ("Hard Reset…", Hard)].into_iter().fold(submenu, |submenu, (label, mode)| {
                let focus = reset_focus.clone();
                let action =
                  history_edit::RewriteHistory { root: reset_root.clone(), rewrite: history_edit::Rewrite::Reset { id: reset_id.clone(), mode } };
                submenu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| focus.dispatch_action(&action, window, cx)))
              })
            })
            .separator()
            .item(
              PopupMenuItem::new("Undo Commit…")
                .disabled(!undoable)
                .on_click(move |_, window, cx| undo_workspace.update(cx, |this, cx| this.undo_commit(undo_id.clone(), window, cx))),
            )
            .separator()
            .item(
              PopupMenuItem::new("Create Tag…")
                .on_click(move |_, window, cx| tag_workspace.update(cx, |this, cx| this.create_tag(tag_id.clone(), window, cx))),
            )
            .map(|menu| {
              tags.iter().fold(menu, |menu, tag| {
                let (workspace, tag) = (tags_workspace.clone(), tag.clone());
                menu.item(
                  PopupMenuItem::new(format!("Delete Tag {tag}…"))
                    .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.delete_tag(tag.clone(), window, cx))),
                )
              })
            })
            .separator()
            .item(
              PopupMenuItem::new(if bookmarked { "Remove Bookmark" } else { "Bookmark Commit" })
                .on_click(move |_, _, cx| bookmark_workspace.update(cx, |this, cx| this.set_bookmark(&bookmark_root, &bookmark_id, !bookmarked, cx))),
            )
            .item(PopupMenuItem::new("Export Patch…").on_click(move |_, window, cx| {
              let id = patch_id.clone();
              patch_workspace.update(cx, |this, cx| this.export_patch("commit.patch", move |root| ws_git::commit_patch(root, &id), window, cx))
            }))
            .item(PopupMenuItem::new("Copy SHA").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy_id.clone()))))
        })
    });
    // The next page of commits is loaded when the list is scrolled to its end (after the wheel stops), or with the button there.
    let more = (paged && self.history.len() >= self.history_limit).then(|| {
      Button::new("history-more")
        .ghost()
        .small()
        .label(format!("Load {HISTORY_PAGE} more commits"))
        .on_click(cx.listener(|this, _, _, cx| this.load_more_history(false, cx)))
    });
    // The scrollbar has a strip of its own beside the list, so that it never covers the rows; it is there only while the rows overflow.
    let list = div().relative().size_full().key_context("HistoryList").track_focus(&self.history_focus).child(
      v_flex()
        .id("history-list")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&self.history_scroll)
        .on_scroll(cx.listener(move |_, _: &ScrollEvent, _, cx| {
          if !paged {
            return;
          }
          cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HISTORY_SCROLL_SETTLE).await;
            let _ = this.update(cx, |this, cx| this.load_more_history(true, cx));
          })
          .detach();
        }))
        .children(rows)
        .children(more),
    );
    crate::components::scrolling_row(list, &self.history_scroll, "history-scrollbar", &cx.entity(), cx).into_any_element()
  }

  /// The field above the History list: choose a branch to compare with, or the branch chosen, with a button to stop comparing.
  pub(super) fn render_compare_field(&self, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let branch_icon = || Icon::empty().path("icons/git-branch.svg").size_4().text_color(theme.muted_foreground);
    // The same field before and after a branch is chosen: it then shows the branch, and choosing it again starts a new choice.
    let input = crate::components::soft_input(&self.compare_filter, cx).prefix(branch_icon());
    let field = if self.compare.is_some() {
      input.suffix(
        Button::new("compare-clear")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/x.svg").size_4())
          .tooltip("Stop comparing")
          .on_click(cx.listener(|this, _, window, cx| this.clear_compare(window, cx))),
      )
    } else {
      // The close button sits inside the field, at its right edge.
      input.when(self.compare_open, |input| {
        input.suffix(
          Button::new("compare-close")
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/x.svg").size_4())
            .tooltip("Close")
            .on_click(cx.listener(|this, _, window, cx| this.close_compare_list(window, cx))),
        )
      })
    };
    let field = div().w_full().child(field).into_any_element();
    div().id("compare-field").test_support().child(field).into_any_element()
  }

  /// The branches under the compare field: the default one, the ones used lately and all the others, each with how many commits
  /// it is behind (↓) and ahead (↑) of the current branch.
  pub(super) fn render_compare_choices(&self, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    if self.compare_choices.is_none() {
      return h_flex()
        .gap_2()
        .p_3()
        .items_center()
        .justify_center()
        .child(Spinner::new().small())
        .child(Label::new("Reading branches…").text_color(theme.muted_foreground))
        .into_any_element();
    }
    // Keep read failures visible in the picker so they are distinct from an empty filter result.
    if let Some(Err(error)) = &self.compare_choices {
      return Label::new(format!("Could not read branches: {error}")).px_3().py_2().text_color(theme.danger).into_any_element();
    }
    let groups = self.matching_compare_branches(cx);
    if groups.default.is_none() && groups.favorites.is_empty() && groups.recent.is_empty() && groups.other.is_empty() {
      return Label::new("No matching branches").px_2().py_1().text_color(theme.muted_foreground).into_any_element();
    }
    let heading =
      |text: &'static str| Label::new(text).flex_none().px_3().pt_2().pb_1().font_weight(FontWeight::SEMIBOLD).text_color(theme.muted_foreground);
    // Use the matcher's saved favorites so clicking a star also moves the branch to its new section.
    let starred = self.projects.active.as_ref().map(|path| self.projects.favorite_branches(path)).unwrap_or_default();
    let row = |branch: &BranchRef, cx: &mut Context<Self>| {
      let name = branch.name.clone();
      h_flex()
        .id(SharedString::from(format!("compare-branch-{}", branch.name)))
        .test_support()
        .h_8()
        // The list scrolls, so a row must never shrink to fit: its height is what keeps the rows apart.
        .flex_none()
        .gap_2()
        .px_3()
        .items_center()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        // The icon and the figures use the muted color the branch menu gives its times, so the name stands out.
        .child(Icon::empty().path("icons/git-branch.svg").size_3p5().text_color(theme.muted_foreground))
        .child(Label::new(branch.name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
        // The counts keep a gap from the name, so a shortened name does not run into them.
        .child(
          div()
            .flex_none()
            .pl_3()
            .child(Label::new(format!("{}↓ {}↑", branch.behind, branch.ahead)).text_size(FONT_SIZE_XS).text_color(theme.muted_foreground)),
        )
        // The star sits at the right edge of the row.
        .child(branch_favorite_button(&branch.name, starred.contains(&branch.name), cx))
        .on_click(cx.listener(move |this, _, window, cx| this.choose_compare_branch(name.clone(), window, cx)))
        .into_any_element()
    };
    let mut list = v_flex()
      .id("compare-list")
      .size_full()
      .overflow_y_scroll()
      .track_scroll(&self.compare_scroll)
      .when(groups.default.is_some(), |list| list.pt_2());
    // The default branch is the first row and needs no heading, as in the branch menu.
    if let Some(branch) = &groups.default {
      list = list.child(row(branch, cx));
    }
    for (label, branches) in [("Favorites", &groups.favorites), ("Recent Branches", &groups.recent), ("Other Branches", &groups.other)] {
      if !branches.is_empty() {
        list = list.child(heading(label)).children(branches.iter().map(|branch| row(branch, cx)).collect::<Vec<_>>());
      }
    }
    // The scrollbar has a strip of its own beside the list, as in History, there only while the rows are taller than the list.
    crate::components::scrolling_row(list, &self.compare_scroll, "compare-scrollbar", &cx.entity(), cx).into_any_element()
  }

  /// The comparison with the chosen branch: its two sides as tabs, the commits of the shown side, and what merging would do.
  pub(super) fn render_compare(&self, view: &CompareView, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let current = self.git.as_ref().map(|git| git.branch.clone()).unwrap_or_default();
    let (behind, ahead) = view.found.as_ref().map_or((0, 0), |found| (found.behind_count, found.ahead_count));
    let tabs = TabBar::new("compare-sides")
      .underline()
      .selected_index(usize::from(view.side == CompareSide::Ahead))
      .on_click(
        cx.listener(|this, index: &usize, _, cx| this.set_compare_side(if *index == 1 { CompareSide::Ahead } else { CompareSide::Behind }, cx)),
      )
      .children([
        Tab::new().cursor_pointer().flex_1().justify_center().label(format!("Behind ({behind})")),
        Tab::new().cursor_pointer().flex_1().justify_center().label(format!("Ahead ({ahead})")),
      ]);
    let list = match &view.found {
      None => h_flex()
        .gap_2()
        .p_3()
        .items_center()
        .justify_center()
        .child(Spinner::new().small())
        .child(Label::new("Comparing…").text_color(theme.muted_foreground))
        .into_any_element(),
      Some(found) => {
        let commits = match view.side {
          CompareSide::Behind => &found.behind,
          CompareSide::Ahead => &found.ahead,
        };
        div().flex_1().min_h_0().flex().flex_col().child(self.commit_list(commits, false, cx)).into_any_element()
      }
    };
    let bold = |text: String| Label::new(text).font_weight(FontWeight::SEMIBOLD);
    let note = |parts: Vec<AnyElement>| {
      h_flex().flex_wrap().justify_center().gap_1().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).children(parts)
    };
    let footer = view.found.as_ref().map(|found| {
      let conflicts = found.conflict_count.unwrap_or_default();
      let message = if conflicts > 0 {
        note(vec![
          bold(format!("{conflicts} conflicted file{}", if conflicts == 1 { "" } else { "s" })).into_any_element(),
          Label::new(format!("when merging {} into {current}", view.branch)).into_any_element(),
        ])
      } else if behind > 0 {
        note(vec![
          Label::new("This will merge").into_any_element(),
          bold(format!("{behind} commit{}", if behind == 1 { "" } else { "s" })).into_any_element(),
          Label::new("from").into_any_element(),
          bold(view.branch.clone()).into_any_element(),
          Label::new("into").into_any_element(),
          bold(current.clone()).into_any_element(),
        ])
      } else {
        note(vec![Label::new("This branch is up to date with").into_any_element(), bold(view.branch.clone()).into_any_element()])
      };
      v_flex()
        .gap_2()
        .px_3()
        .pb_3()
        .pt_2()
        .items_center()
        .child(if conflicts > 0 {
          Icon::empty().path("icons/triangle-alert.svg").size_4().text_color(palette.conflicted)
        } else {
          Icon::new(IconName::Check).size_4().text_color(palette.new)
        })
        .child(message)
        .when(behind > 0, |footer| {
          footer.child(
            div().w_full().child(
              Button::new("compare-merge")
                .primary()
                .w_full()
                .label(if self.git.as_ref().is_some_and(|git| git.operation == ws_git::Operation::Merge) {
                  "Resolve merge conflicts"
                } else {
                  "Create a merge commit"
                })
                .loading(self.merge_task.is_some())
                .disabled(self.merge_task.is_some() || self.remote_work.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.merge_compare(window, cx))),
            ),
          )
        })
    });
    v_flex()
      .flex_1()
      .min_h_0()
      .gap_2()
      .child(div().px_3().child(tabs))
      .child(v_flex().flex_1().min_h_0().gap_2().bg(palette.background).child(list).children(footer))
      .into_any_element()
  }
}
