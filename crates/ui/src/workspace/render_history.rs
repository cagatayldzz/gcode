//! The commit history list and the branch compare views.

use super::*;
use crate::components::KeyboardStop as _;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use crate::time_periods::time_period;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::menu::PopupMenuItem;

/// How far an avatar of a commit's co-author reaches over the one before it.
const AVATAR_OVERLAP: Rems = rems(-0.4);

/// What a commit's row shows beyond the commit itself. Only History has these.
#[derive(Default)]
pub(super) struct CommitMarks {
  /// The checked-out branch, on the commit it stands on.
  pub(super) branch: Option<SharedString>,
  /// This is the newest commit the remote has.
  pub(super) published: bool,
}

impl Workspace {
  /// A list of commits: who made each and when, its subject, then its short id, tags and an arrow while the remote does not have it.
  /// `more` scrolls under the last commit: the button for a further page.
  pub(super) fn commit_list(&self, commits: &[CommitInfo], more: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    if commits.is_empty() {
      return Label::new(tr("renderHistoryNoCommits")).px_2().py_2().text_color(theme.muted_foreground).into_any_element();
    }
    let rows = commits.iter().map(|commit| self.commit_entry(commit, "compare-fold", CommitMarks::default(), cx));
    let rows: Vec<Div> = rows.collect();
    let list = v_flex().id("compare-commits").size_full().overflow_y_scroll().track_scroll(&self.history_scroll).children(rows).children(more);
    crate::components::scrolling_row(list, &self.history_scroll, "compare-scrollbar", cx).into_any_element()
  }

  /// One commit of a sidebar list and, under it, the files it changed. History and the branch comparison share it, so that a
  /// commit looks and unfolds the same in both.
  pub(super) fn commit_entry(&self, commit: &CommitInfo, fold: &str, marks: CommitMarks, cx: &mut Context<Self>) -> Div {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let id = commit.id.clone();
    let selected = self.commit_row_selected(&commit.id);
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
    let (open, files) = self.unfolded_files(&commit.id, cx);
    let CommitMarks { branch, published } = marks;
    // Share the row frame with Search so the two sidebar lists have the same dividers and alignment.
    let row = crate::components::sidebar_list_row(&palette)
      .id(SharedString::from(format!("commit-{}", commit.id)))
      .relative()
      .w_full()
      .min_w_0()
      .py_2()
      // An unfolded row has no line under it: the line moves below its files, which belong to it.
      .when(open, |row| row.border_b_0())
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(
        // Three lines, as an inbox card has: who and when, the subject on a line of its own, then where the commit stands.
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          .child(
            h_flex()
              .h_5()
              .min_w_0()
              .gap_1p5()
              .items_center()
              .text_size(FONT_SIZE_SM)
              .text_color(theme.muted_foreground)
              .child(h_flex().flex_none().items_center().children(avatars))
              .child(div().flex_1().min_w_0().truncate().child(names.join(", ")))
              .child(div().flex_none().child(ago_short(commit.time))),
          )
          .child(div().w_full().truncate().font_weight(FontWeight::SEMIBOLD).child(commit.summary.clone()))
          .child(
            // A fixed height, so rows with and without marks are equally tall.
            h_flex()
              .h_5()
              .min_w_0()
              .gap_1p5()
              .items_center()
              // A commit that joins two lines of work says so here, as no graph is drawn beside the list.
              .when(commit.parents.len() > 1, |line| {
                line.child(Icon::empty().path("icons/git-merge.svg").size_3p5().flex_none().text_color(theme.muted_foreground))
              })
              .child(div().flex_none().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(commit.short.clone()))
              // Takes the width that is left, which keeps the marks at the right edge.
              .child(div().flex_1())
              .children(commit.tags.iter().take(2).map(|tag| {
                div()
                  .min_w_0()
                  .max_w_24()
                  .truncate()
                  .px_1p5()
                  .rounded_md()
                  .bg(palette.hover)
                  .text_size(FONT_SIZE_SM)
                  .text_color(theme.muted_foreground)
                  .child(tag.clone())
              }))
              // The checked-out branch, on the commit it stands on.
              .children(branch.map(|branch| {
                h_flex()
                  .min_w_0()
                  .max_w_32()
                  .px_1p5()
                  .gap_1()
                  .items_center()
                  .rounded_md()
                  .bg(palette.accent)
                  .text_size(FONT_SIZE_SM)
                  .text_color(palette.on_accent)
                  .child(Icon::empty().path("icons/git-branch.svg").size_3().flex_none())
                  .child(div().min_w_0().truncate().child(branch))
              }))
              // Where the remote's branch stands.
              .when(published, |line| line.child(Icon::empty().path("icons/cloud.svg").size_3p5().flex_none().text_color(palette.modified)))
              .when(commit.unpushed, |line| {
                line.child(
                  div()
                    .id(SharedString::from(format!("unpushed-{}", commit.id)))
                    .size_5()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(palette.hover)
                    .tooltip(|window, cx| Tooltip::new(tr("historyNotPushedYet")).build(window, cx))
                    .child(Icon::empty().path("icons/arrow-up.svg").size_4().text_color(theme.muted_foreground)),
                )
              })
              // The arrow says that there is more under the row, and turns up while that is shown.
              .child(
                Icon::empty()
                  .path(if open { "icons/chevron-up.svg" } else { "icons/chevron-down.svg" })
                  .size_4()
                  .flex_none()
                  .text_color(theme.muted_foreground),
              ),
          ),
      )
      // A click shows the commit and unfolds its files; another one folds them.
      .on_click(cx.listener(move |this, _, _, cx| {
        this.select_commit(id.clone(), cx);
        this.toggle_commit_files(id.clone(), cx);
      }));
    let row = row.test_support().native_context_menu(self.commit_menu(commit, cx), cx);
    v_flex().flex_none().w_full().min_w_0().when(open, |entry| entry.border_b_1().border_color(crate::theme::row_divider(&palette))).child(row).child(
      Collapsible::new()
        .w_full()
        .motion_id(SharedString::from(format!("{fold}-{}", commit.id)))
        .open(open)
        .content(v_flex().w_full().min_w_0().children(files)),
    )
  }

  /// The right-click menu of a commit: reverting, branching, rewriting, tagging and copying.
  pub(super) fn commit_menu(
    &self,
    commit: &CommitInfo,
    cx: &mut Context<Self>,
  ) -> impl Fn(crate::menu::Menu, &mut Window, &mut App) -> crate::menu::Menu + 'static {
    let workspace = cx.entity();
    // Only the last commit, and only while the remote does not have it, can be undone.
    let undoable = self.history.first().is_some_and(|tip| tip.id == commit.id) && commit.unpushed;
    let (menu_workspace, menu_id) = (workspace.clone(), commit.id.clone());
    let menu_tags = commit.tags.clone();
    let bookmarked = self.projects.active.as_ref().is_some_and(|root| self.projects.bookmarks(root).contains(&commit.id));
    let menu_root = self.projects.active.clone().unwrap_or_default();
    let menu_current = self.git.as_ref().map(|git| git.branch.clone()).unwrap_or_default();
    move |menu, window, cx| {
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
      let (pick_workspace, pick_id, pick_current) = (menu_workspace.clone(), menu_id.clone(), menu_current.clone());
      menu
        .item(
          PopupMenuItem::new(tr("historyRevertChanges"))
            .icon(Icon::empty().path("icons/undo-2.svg"))
            .on_click(move |_, window, cx| revert_workspace.update(cx, |this, cx| this.confirm_revert_commit(revert_id.clone(), window, cx))),
        )
        .item(
          PopupMenuItem::new(tr("historyCreateBranch"))
            .icon(Icon::empty().path("icons/git-branch.svg"))
            .on_click(move |_, window, cx| branch_workspace.update(cx, |this, cx| this.branch_from_commit(branch_id.clone(), window, cx))),
        )
        .submenu(tr("historyCherryPick"), window, cx, move |submenu, _, cx| {
          let branches = pick_workspace.read(cx).branches.clone();
          branches.into_iter().filter(|entry| entry.remote.is_none() && entry.name != pick_current).fold(submenu, |submenu, entry| {
            let (workspace, id, branch) = (pick_workspace.clone(), pick_id.clone(), entry.name.clone());
            submenu.item(
              PopupMenuItem::new(entry.name)
                .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.cherry_pick_commit(id.clone(), branch.clone(), window, cx))),
            )
          })
        })
        .item(PopupMenuItem::new(tr("historyReorderOrSquash")).on_click(move |_, window, cx| {
          sequence_focus.dispatch_action(&sequence, window, cx);
        }))
        .submenu(tr("historyResetCommit"), window, cx, move |submenu, _, _| {
          use ws_git::ResetMode::{Hard, Mixed, Soft};
          [(tr("renderHistorySoftReset"), Soft), (tr("historyMixedReset"), Mixed), (tr("renderHistoryHardReset"), Hard)].into_iter().fold(
            submenu,
            |submenu, (label, mode)| {
              let focus = reset_focus.clone();
              let action =
                history_edit::RewriteHistory { root: reset_root.clone(), rewrite: history_edit::Rewrite::Reset { id: reset_id.clone(), mode } };
              submenu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| focus.dispatch_action(&action, window, cx)))
            },
          )
        })
        .separator()
        .item(
          PopupMenuItem::new(tr("historyUndoCommit"))
            .disabled(!undoable)
            .on_click(move |_, window, cx| undo_workspace.update(cx, |this, cx| this.undo_commit(undo_id.clone(), window, cx))),
        )
        .separator()
        .item(
          PopupMenuItem::new(tr("renderHistoryCreateTag"))
            .on_click(move |_, window, cx| tag_workspace.update(cx, |this, cx| this.create_tag(tag_id.clone(), window, cx))),
        )
        .map(|menu| {
          tags.iter().fold(menu, |menu, tag| {
            let (workspace, tag) = (tags_workspace.clone(), tag.clone());
            menu.item(
              PopupMenuItem::new(trf("historyDeleteTagTag", &[&tag]))
                .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.delete_tag(tag.clone(), window, cx))),
            )
          })
        })
        .separator()
        .item(
          PopupMenuItem::new(if bookmarked { tr("historyRemoveBookmark") } else { tr("historyBookmarkCommit") })
            .on_click(move |_, _, cx| bookmark_workspace.update(cx, |this, cx| this.set_bookmark(&bookmark_root, &bookmark_id, !bookmarked, cx))),
        )
        .item(PopupMenuItem::new(tr("historyExportPatch")).on_click(move |_, window, cx| {
          let id = patch_id.clone();
          patch_workspace.update(cx, |this, cx| this.export_patch("commit.patch", move |root| ws_git::commit_patch(root, &id), window, cx))
        }))
        .item(
          PopupMenuItem::new(tr("renderHistoryCopySha")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy_id.clone()))),
        )
    }
  }

  /// The search row that narrows the branch list, the same as the one over the commits in History. While a comparison waits
  /// behind the list, a button at the end of the row goes back to it.
  pub(super) fn render_compare_field(&self, cx: &mut Context<Self>) -> AnyElement {
    let close = self.compare.is_some().then(|| {
      Button::new("compare-close")
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/x.svg").size_4())
        .tooltip(tr("commonClose"))
        .on_click(cx.listener(|this, _, window, cx| this.close_compare_list(window, cx)))
    });
    let row = crate::components::search_row(&self.compare_filter, cx).children(close);
    div().id("compare-field").test_support().flex_none().w_full().child(row).into_any_element()
  }

  /// The branch being compared with: choosing it lists the branches again, and the button beside it ends the comparison.
  pub(super) fn render_compare_target(&self, view: &CompareView, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    h_flex()
      .flex_none()
      .gap_2()
      .px_3()
      .items_center()
      .child(Label::new(tr("historyComparedWith")).flex_none().text_color(theme.muted_foreground))
      .child(
        div().flex_1().min_w_0().child(
          Button::new("compare-change")
            .outline()
            .small()
            .max_w_full()
            .icon(Icon::empty().path("icons/git-branch.svg").size_4())
            .label(view.branch.clone())
            .dropdown_caret(true)
            .tooltip(tr("historyChangeBranch"))
            .on_click(cx.listener(|this, _, window, cx| {
              this.open_compare_list(cx);
              // Typing narrows the list at once.
              this.compare_filter.update(cx, |input, cx| input.focus(window, cx));
            })),
        ),
      )
      .child(
        Button::new("compare-clear")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/x.svg").size_4())
          .tooltip(tr("historyStopComparing"))
          .on_click(cx.listener(|this, _, window, cx| this.clear_compare(window, cx))),
      )
      .into_any_element()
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
        .child(Label::new(tr("historyReadingBranches")).text_color(theme.muted_foreground))
        .into_any_element();
    }
    // Keep read failures visible in the picker so they are distinct from an empty filter result.
    if let Some(Err(error)) = &self.compare_choices {
      // A missing branch is said in plain words, with the button that puts it right.
      if let Some(repair) = &self.head_repair {
        let (said, action) = match repair {
          ws_git::HeadRepair::FirstCommit => (tr("historyRepositoryNo").to_string(), tr("historyCreateInitial").to_string()),
          ws_git::HeadRepair::Switch(branch) => (tr("historyCurrentBranch").to_string(), trf("historySwitchBranch", &[&branch])),
          ws_git::HeadRepair::Track(branch) => (tr("historyCurrentBranch").to_string(), trf("historyCheckOutBranch", &[&branch])),
        };
        return v_flex()
          .gap_2()
          .px_3()
          .py_2()
          .items_start()
          .child(Label::new(said).text_color(theme.muted_foreground))
          .child(
            Button::new("repair-head")
              .primary()
              .small()
              .label(action)
              .loading(self.head_repair_task.is_some())
              .on_click(cx.listener(|this, _, window, cx| this.repair_missing_branch(window, cx))),
          )
          .into_any_element();
      }
      return Label::new(trf("historyReadBranchesFailed", &[&error])).px_3().py_2().text_color(theme.danger).into_any_element();
    }
    let groups = self.matching_compare_branches(cx);
    if groups.default.is_none() && groups.pinned.is_empty() && groups.favorites.is_empty() && groups.recent.is_empty() && groups.other.is_empty() {
      // A repository with a single branch is said to have none to compare with, rather than that nothing matched.
      let said = if self.compare_filter.read(cx).value().trim().is_empty() { tr("gitPanelNoOtherBranches") } else { tr("commonNoMatching") };
      return Label::new(said).px_3().py_2().text_color(theme.muted_foreground).into_any_element();
    }
    // The headings are those of the thread list. Their ids do not change with the language of the interface.
    let heading = |id: SharedString, title: &'static str, cx: &mut Context<Self>| crate::components::list_heading(id, title, cx);
    // Use the matcher's saved favorites so clicking a star also moves the branch to its new section.
    let starred = self.projects.active.as_ref().map(|path| self.projects.favorite_branches(path)).unwrap_or_default();
    let pins = self.projects.active.as_ref().map(|path| self.projects.pinned_branches(path)).unwrap_or_default();
    let row = |branch: &BranchRef, cx: &mut Context<Self>| {
      let name = branch.name.clone();
      h_flex()
        .id(SharedString::from(format!("compare-branch-{}", branch.name)))
        .test_support()
        .keyboard_row(cx)
        .aria_label(branch.name.clone())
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
        .when(pins.contains(&branch.name), |row| row.child(branch_pin_mark(cx)))
        // The counts keep a gap from the name, so a shortened name does not run into them.
        .child(
          div()
            .flex_none()
            .pl_3()
            .child(Label::new(format!("{}↓ {}↑", branch.behind, branch.ahead)).text_size(FONT_SIZE_XS).text_color(theme.muted_foreground)),
        )
        // The star sits at the right edge of the row.
        .child({
          let (this, branch_name) = (cx.entity(), branch.name.clone());
          branch_favorite_button(&branch.name, starred.contains(&branch.name), cx, move |_, _, cx| {
            this.update(cx, |this, cx| this.toggle_favorite_branch(&branch_name, cx))
          })
        })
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
    let named = [
      ("pinned", tr("navPinned"), &groups.pinned),
      ("favorites", tr("commonFavorites"), &groups.favorites),
      ("recent", tr("navRecent"), &groups.recent),
    ];
    for (key, title, branches) in named {
      if !branches.is_empty() {
        list = list.child(heading(format!("compare-group-{key}").into(), title, cx));
        list = list.children(branches.iter().map(|branch| row(branch, cx)).collect::<Vec<_>>());
      }
    }
    // The rest are parted by the day of their latest commit, told by the user's clock. They come newest first, so a heading goes
    // wherever the period changes.
    let zone = jiff::tz::TimeZone::system();
    let now = jiff::Timestamp::now();
    let mut period = None;
    for branch in &groups.other {
      let next = time_period(branch.time, now, &zone);
      if period != Some(next) {
        period = Some(next);
        list = list.child(heading(format!("compare-group-{next:?}").into(), next.title(), cx));
      }
      list = list.child(row(branch, cx));
    }
    // The scrollbar has a strip of its own beside the list, as in History, there only while the rows are taller than the list.
    crate::components::scrolling_row(list, &self.compare_scroll, "compare-scrollbar", cx).into_any_element()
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
        Tab::new().cursor_pointer().flex_1().justify_center().label(trf("historyBehindBehind", &[&behind])),
        Tab::new().cursor_pointer().flex_1().justify_center().label(trf("historyAheadAhead", &[&ahead])),
      ]);
    let list = match &view.found {
      None => h_flex()
        .gap_2()
        .p_3()
        .items_center()
        .justify_center()
        .child(Spinner::new().small())
        .child(Label::new(tr("renderHistoryComparing")).text_color(theme.muted_foreground))
        .into_any_element(),
      Some(found) => {
        let (commits, count) = match view.side {
          CompareSide::Behind => (&found.behind, found.behind_count),
          CompareSide::Ahead => (&found.ahead, found.ahead_count),
        };
        // The button stands under the last commit while the side has more than are listed.
        let more = (commits.len() < count).then(|| {
          div()
            .flex_none()
            .w_full()
            .p_3()
            .child(
              crate::components::load_more_button("compare-more", trf("graphLoadHistoryPage", &[&HISTORY_PAGE]), view.loading_more)
                .on_click(cx.listener(|this, _, window, cx| this.load_more_compare(window, cx))),
            )
            .into_any_element()
        });
        div().flex_1().min_h_0().flex().flex_col().child(self.commit_list(commits, more, cx)).into_any_element()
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
          bold(trf("historyConflictsConflicted", &[&conflicts, &(if conflicts == 1 { "" } else { "s" })])).into_any_element(),
          Label::new(trf("historyWhenMergingInto", &[&view.branch, &current])).into_any_element(),
        ])
      } else if behind > 0 {
        note(vec![
          Label::new(tr("historyMerge")).into_any_element(),
          bold(trf("historyBehindCommitS", &[&behind, &(if behind == 1 { "" } else { "s" })])).into_any_element(),
          Label::new("from").into_any_element(),
          bold(view.branch.clone()).into_any_element(),
          Label::new("into").into_any_element(),
          bold(current.clone()).into_any_element(),
        ])
      } else {
        note(vec![Label::new(tr("historyBranchUpDate")).into_any_element(), bold(view.branch.clone()).into_any_element()])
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
                  tr("commonResolveMerge")
                } else {
                  tr("historyCreateMerge")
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
      .child(v_flex().flex_1().min_h_0().gap_2().child(list).children(footer))
      .into_any_element()
  }
}
