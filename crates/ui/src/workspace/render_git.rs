//! The Git toolbar and the Changes list.

use super::*;
use crate::{SelectNextRow, SelectPreviousRow};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::ElementExt as _;

/// The fixed height of a line in the Changes list: the virtualized list needs every row's height before it draws.
const COMPACT_CHANGE_ROW_HEIGHT: Pixels = px(28.);

impl Workspace {
  /// Resolve the shared row height used by the Changes list and its scroll logic.
  fn change_row_height(&self, rem_size: Pixels) -> Pixels {
    if self.all_changes_open {
      crate::all_changes::first_file_header_height(rem_size)
    } else {
      COMPACT_CHANGE_ROW_HEIGHT
    }
  }

  /// The row sizes of the Changes list, rebuilt when the count or height changes.
  fn change_sizes(&self, count: usize, height: Pixels) -> Rc<Vec<Size<Pixels>>> {
    let mut cached = self.change_sizes.borrow_mut();
    if cached.len() != count || cached.first().is_some_and(|size| size.height != height) {
      *cached = Rc::new(vec![size(px(0.), height); count]);
    }
    cached.clone()
  }

  /// The bar above the editor in the Git tab: the branch with its menu, and the one button that keeps the branch in step with
  /// its remote: publish, push, pull or fetch, whichever the branch needs.
  pub(super) fn render_git_toolbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    // A pending clone has no branch or remote summary yet, so show its progress in the sync toolbar's place.
    if let Some(work) = self.clone_work.as_ref().filter(|work| self.projects.active.as_ref() == Some(&work.root)) {
      let palette = colors(cx);
      let detail = work.progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
      let fraction = work.fraction.load(Ordering::Relaxed) as f32 / 1000.;
      return Some(
        h_flex()
          .h_12()
          .flex_none()
          .bg(palette.rail)
          .border_b_1()
          .border_color(palette.border)
          .child(
            div()
              .relative()
              .w_56()
              .h_full()
              .overflow_hidden()
              .border_r_1()
              .border_color(palette.border)
              .child(div().absolute().left_0().top_0().bottom_0().w(relative(fraction)).bg(cx.theme().primary.opacity(0.15)))
              .child(
                h_flex().size_full().items_center().gap_2().px_3().child(Spinner::new().small()).child(
                  v_flex()
                    .min_w_0()
                    .child(Label::new("Cloning repository").font_weight(FontWeight::SEMIBOLD))
                    .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).overflow_hidden().text_ellipsis()),
                ),
              ),
          )
          .into_any_element(),
      );
    }
    let git = self.git.as_ref()?;
    let theme = cx.theme().clone();
    let accent = theme.primary;
    let palette = colors(cx);
    let picker = self.render_branch_picker(&git.branch, cx);
    let sync = git.sync.as_ref().filter(|_| git.operation == ws_git::Operation::Idle).map(|sync| {
      let (icon, title, count) = if !sync.upstream {
        ("icons/upload.svg", "Publish branch".to_string(), 0)
      } else if sync.behind > 0 {
        ("icons/arrow-down.svg", format!("Pull {}", sync.remote), sync.behind)
      } else if sync.ahead > 0 {
        ("icons/arrow-up.svg", format!("Push {}", sync.remote), sync.ahead)
      } else {
        ("icons/refresh-cw.svg", format!("Fetch {}", sync.remote), 0)
      };
      let detail = if let Some(work) = self.remote_work_here() {
        work.progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
      } else if sync.counts_error.is_some() {
        "Could not compare with the remote".to_string()
      } else if !sync.has_commits {
        "Commit your changes first".to_string()
      } else if !sync.upstream {
        format!("Publish this branch to {}", sync.remote)
      } else {
        match sync.last_fetched {
          Some(time) => format!("Last fetched {}", time_ago(time)),
          None => "Never fetched".to_string(),
        }
      };
      Button::new("sync-remote")
        .custom(ButtonCustomVariant::new(cx).color(palette.rail).foreground(palette.text).hover(palette.hover).active(palette.hover))
        .cursor_pointer()
        .border_0()
        .h_12()
        .w_56()
        .rounded_none()
        .disabled(!sync.has_commits || !self.remote_sync_ready())
        .child(
          h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(match self.remote_work_here() {
              Some(_) => Spinner::new().small().into_any_element(),
              None => Icon::empty().path(icon).size_5().text_color(theme.muted_foreground).into_any_element(),
            })
            .child(
              v_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .child(
                  Label::new(self.remote_work_here().map_or(title.into(), |work| {
                    if work.fetching_after_push.load(Ordering::Relaxed) {
                      format!("Fetching {}", sync.remote).into()
                    } else {
                      work.title.clone()
                    }
                  }))
                  .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                  Label::new(detail)
                    .text_size(FONT_SIZE_SM)
                    .text_color(theme.muted_foreground)
                    .max_w_full()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis(),
                ),
            )
            // The count with an arrow for the direction (up to push, down to pull), in the shared gray pill.
            .when(count > 0, |row| {
              let arrow = if sync.behind > 0 { "icons/arrow-down.svg" } else { "icons/arrow-up.svg" };
              row.child(
                status_badge(cx)
                  .px_1p5()
                  .gap_0p5()
                  .text_size(FONT_SIZE_XS)
                  .font_weight(FontWeight::SEMIBOLD)
                  .child(count.to_string())
                  .child(Icon::empty().path(arrow).size_3().text_color(palette.text)),
              )
            }),
        )
        .on_click(cx.listener(|this, _, window, cx| this.sync_remote(window, cx)))
    });
    Some(
      h_flex()
        .flex_none()
        .h_12()
        .bg(palette.rail)
        .border_b_1()
        .border_color(palette.border)
        .child({
          // The slot is measured: the branch menu opens at its bottom left corner.
          let slot = self.branch_trigger_bounds.clone();
          div().h_12().border_r_1().border_color(palette.border).child(picker).on_prepaint(move |bounds, _, _| slot.set(bounds))
        })
        .when(git.operation != ws_git::Operation::Idle, |bar| {
          let operation = git.operation;
          let busy = self.merge_task.is_some();
          bar.child(
            h_flex()
              .px_2()
              .gap_2()
              .child(Label::new(format!("{} in progress", operation.label())))
              .when(operation == ws_git::Operation::Merge || operation.can_resume(), |row| {
                row.child(
                  Button::new("continue-git-operation")
                    .small()
                    .disabled(busy)
                    .label(if operation == ws_git::Operation::Merge { "Resolve" } else { "Continue" })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ContinueGitOperation), cx)),
                )
              })
              .when(operation.can_resume(), |row| {
                row
                  .child(
                    Button::new("skip-git-operation")
                      .small()
                      .disabled(busy)
                      .label("Skip")
                      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::SkipGitOperation), cx)),
                  )
                  .child(
                    Button::new("abort-git-operation")
                      .small()
                      .disabled(busy)
                      .label("Abort")
                      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::AbortGitOperation), cx)),
                  )
              })
              .when(!operation.can_resume() && operation != ws_git::Operation::Merge, |row| {
                row.child(Label::new("Finish in the terminal").text_color(theme.muted_foreground))
              }),
          )
        })
        .children(sync.map(|button| {
          // While a push, pull or fetch runs, a soft fill of the accent color grows across the button from left to right as
          // far as git has got.
          let fill = div().absolute().top_0().bottom_0().left_0().bg(accent.opacity(0.15));
          let fill = if let Some(work) = self.remote_work_here() {
            Some(fill.w(relative(work.shown())).into_any_element())
          } else {
            self.remote_finish.clone().filter(|(_, _, root)| job_scope::shown_in(root, self.projects.active.as_deref())).map(|(from, run, _)| {
              fill
                .with_animation(("remote-finish", run), Animation::new(REMOTE_FINISH), move |fill, delta| {
                  fill.w(relative(from + (1. - from) * delta))
                })
                .into_any_element()
            })
          };
          div().relative().h_12().overflow_hidden().border_r_1().border_color(palette.border).child(button).children(fill)
        }))
        // A way out of a transfer that hangs or was started by mistake. Its cell ends with a divider, like the cells around it, so the
        // arrow that follows sits between two lines.
        .children(self.remote_work_here().map(|work| {
          let cancel = work.cancel.clone();
          div().h_12().border_r_1().border_color(palette.border).child(
            Button::new("cancel-sync")
              .ghost()
              .h_12()
              .rounded_none()
              .icon(IconName::Close)
              .tooltip("Cancel")
              .accessibility_label("Cancel the transfer")
              .on_click(move |_, _, _| cancel.cancel()),
          )
        }))
        // The arrow beside the button opens the other remote actions, which the button's choice, based on the last fetch, hides.
        // Align the menu's right edge with the arrow so it opens beneath the button and extends left.
        .children(self.git.as_ref().and_then(|git| git.sync.as_ref()).filter(|sync| sync.upstream && sync.has_commits).map(|sync| {
          let (workspace, remote) = (cx.entity().downgrade(), sync.remote.clone());
          let ready = self.remote_sync_ready();
          div().h_12().border_r_1().border_color(palette.border).child(
            Button::new("sync-menu")
              .custom(ButtonCustomVariant::new(cx).color(palette.rail).foreground(palette.text).hover(palette.hover).active(palette.hover))
              .cursor_pointer()
              .border_0()
              .h_12()
              .rounded_none()
              .disabled(!ready)
              .icon(Icon::empty().path("icons/chevron-down.svg").size_4())
              .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let (fetch, pull) = (workspace.clone(), workspace.clone());
                menu
                  .item(PopupMenuItem::new(format!("Fetch {remote}")).icon(Icon::empty().path("icons/refresh-cw.svg")).on_click(
                    move |_, window, cx| {
                      let _ = fetch.update(cx, |workspace, cx| workspace.fetch_remote(window, cx));
                    },
                  ))
                  .item(PopupMenuItem::new(format!("Pull {remote}")).icon(Icon::empty().path("icons/arrow-down.svg")).on_click(
                    move |_, window, cx| {
                      let _ = pull.update(cx, |workspace, cx| workspace.pull_remote(window, cx));
                    },
                  ))
              }),
          )
        }))
        .into_any_element(),
    )
  }

  /// The changed files whose path contains the filter text (all of them without one).
  fn visible_changes(&self, query: &str) -> Vec<&ws_git::Change> {
    let Some(git) = self.git.as_ref() else { return Vec::new() };
    git.changes.iter().filter(|change| query.is_empty() || change.path.to_string_lossy().to_lowercase().contains(query)).collect()
  }

  /// ↑ in the Changes or History list: the row above the chosen one.
  pub(super) fn select_previous_row(&mut self, _: &SelectPreviousRow, window: &mut Window, cx: &mut Context<Self>) {
    self.select_adjacent_row(-1, window, cx);
  }

  /// ↓ in the Changes or History list: the row below the chosen one.
  pub(super) fn select_next_row(&mut self, _: &SelectNextRow, window: &mut Window, cx: &mut Context<Self>) {
    self.select_adjacent_row(1, window, cx);
  }

  /// Chooses the row `step` places from the chosen one in the list that is shown, and brings it into view. With none chosen, ↓ takes the
  /// first row and ↑ the last. Stops at the ends.
  fn select_adjacent_row(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
    let next = |current: Option<usize>, len: usize| -> Option<usize> {
      match current {
        _ if len == 0 => None,
        None if step > 0 => Some(0),
        None => Some(len - 1),
        Some(index) => Some(index.saturating_add_signed(step).min(len - 1)),
      }
    };
    match self.git_view {
      GitView::Changes => {
        let query = self.changes_filter.read(cx).value().trim().to_lowercase();
        let paths: Vec<PathBuf> = self.visible_changes(&query).into_iter().map(|change| change.path.clone()).collect();
        let current = self.selected_change.as_ref().and_then(|selected| paths.iter().position(|path| path == selected));
        let Some(index) = next(current, paths.len()) else { return };
        self.chosen_changes.clear();
        self.choice_anchor = Some(paths[index].clone());
        self.open_change(paths[index].clone(), cx);
        // Scrolls only when the row is out of view, so that the list does not jump on every key.
        let (viewport, offset) = (self.changes_scroll.bounds().size.height, -self.changes_scroll.base_handle().offset().y);
        let height = self.change_row_height(window.rem_size());
        let (top, bottom) = (height * index as f32, height * (index + 1) as f32);
        if top < offset {
          self.changes_scroll.scroll_to_item(index, ScrollStrategy::Top);
        } else if bottom > offset + viewport {
          self.changes_scroll.scroll_to_item(index, ScrollStrategy::Bottom);
        }
      }
      GitView::History if self.compare.is_none() && !self.compare_open => {
        let current = self.selected_commit.as_ref().and_then(|selected| self.history.iter().position(|commit| commit.id == *selected));
        let Some(index) = next(current, self.history.len()) else { return };
        self.select_commit(self.history[index].id.clone(), cx);
        self.history_scroll.scroll_to_item(index);
      }
      GitView::History => {}
    }
  }

  /// ⌘-click: adds a file to the chosen ones, or takes it out. The file that is open starts the choice.
  fn toggle_change_choice(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    if self.chosen_changes.is_empty() {
      self.chosen_changes.extend(self.selected_change.clone());
    }
    if !self.chosen_changes.remove(&file) {
      self.chosen_changes.insert(file.clone());
    }
    self.choice_anchor = Some(file);
    cx.notify();
  }

  /// ⇧-click: chooses every file of the list between the one chosen last and this one.
  fn extend_change_choice(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    let query = self.changes_filter.read(cx).value().trim().to_lowercase();
    let paths: Vec<PathBuf> = self.visible_changes(&query).into_iter().map(|change| change.path.clone()).collect();
    let anchor = self.choice_anchor.clone().or_else(|| self.selected_change.clone()).unwrap_or_else(|| file.clone());
    if let (Some(from), Some(to)) = (paths.iter().position(|path| *path == anchor), paths.iter().position(|path| *path == file)) {
      self.chosen_changes = paths[from.min(to)..=from.max(to)].iter().cloned().collect();
    }
    cx.notify();
  }

  /// The files chosen together that are still changed, in the order of the list; more than one only when several were chosen.
  fn chosen_changed_files(&self) -> Vec<PathBuf> {
    let Some(git) = self.git.as_ref() else { return Vec::new() };
    git.changes.iter().filter(|change| self.chosen_changes.contains(&change.path)).map(|change| change.path.clone()).collect()
  }

  /// The right-click menu of several chosen files: what can be done to all of them at once.
  fn chosen_menu(menu: PopupMenu, workspace: &Entity<Self>, files: &[PathBuf], busy: bool) -> PopupMenu {
    let count = files.len();
    let extensions: HashSet<String> =
      files.iter().filter_map(|file| file.extension().map(|extension| extension.to_string_lossy().into_owned())).collect();
    let common_extension =
      (extensions.len() == 1 && files.iter().all(|file| file.extension().is_some())).then(|| extensions.into_iter().next()).flatten();
    let (discard, ignore, ignore_extension, include, exclude) =
      (workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone(), workspace.clone());
    let (discard_files, ignore_files, include_files, exclude_files) = (files.to_vec(), files.to_vec(), files.to_vec(), files.to_vec());
    let copied = files.iter().map(|file| file.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
    menu
      .item(PopupMenuItem::new(format!("Discard {count} Selected Changes…")).icon(Icon::empty().path("icons/trash.svg")).disabled(busy).on_click(
        move |_, window, cx| {
          discard.update(cx, |this, cx| {
            this.confirm_discard_changes(discard_files.clone(), window, cx);
            this.chosen_changes.clear();
          })
        },
      ))
      .separator()
      .item(PopupMenuItem::new(format!("Ignore {count} Selected Files (Add to .gitignore)")).icon(Icon::empty().path("icons/eye-off.svg")).on_click(
        move |_, window, cx| {
          let patterns = ignore_files.iter().map(|file| format!("/{}", file.display())).collect();
          ignore.update(cx, |this, cx| {
            this.ignore_patterns(patterns, window, cx);
            this.chosen_changes.clear();
          })
        },
      ))
      .when_some(common_extension, |menu, extension| {
        menu.item(
          PopupMenuItem::new(format!("Ignore All .{extension} Files (Add to .gitignore)"))
            .icon(Icon::empty().path("icons/eye-off.svg"))
            .on_click(move |_, window, cx| ignore_extension.update(cx, |this, cx| this.ignore_patterns(vec![format!("*.{extension}")], window, cx))),
        )
      })
      .separator()
      .item(PopupMenuItem::new("Include Selected Files").icon(Icon::empty().path("icons/check.svg")).on_click(move |_, _, cx| {
        include.update(cx, |this, cx| {
          for file in &include_files {
            this.excluded.remove(file);
          }
          cx.notify();
        })
      }))
      .item(PopupMenuItem::new("Exclude Selected Files").icon(Icon::empty().path("icons/x.svg")).on_click(move |_, _, cx| {
        exclude.update(cx, |this, cx| {
          this.excluded.extend(exclude_files.iter().cloned());
          cx.notify();
        })
      }))
      .separator()
      .item(
        PopupMenuItem::new("Copy Relative Paths")
          .icon(Icon::empty().path("icons/copy.svg"))
          .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
      )
  }

  /// A virtualized Changes row takes its height from the list and uses the list's width: a virtual list lays its rows out
  /// at their content width, so a percentage would leave short rows narrow and long ones unclipped.
  fn change_row(&self, change: &ws_git::Change, width: Pixels, height: Pixels, last: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = cx.entity();
    let root = self.projects.active.clone().unwrap_or_default();
    let file = change.path.clone();
    let selected = self.selected_change.as_ref() == Some(&change.path) || self.chosen_changes.contains(&change.path);
    // Right-clicking one of several chosen files acts on all of them.
    let chosen = Some(self.chosen_changes.len())
      .filter(|count| *count > 1)
      .filter(|_| self.chosen_changes.contains(&change.path))
      .map(|_| self.chosen_changed_files())
      .filter(|files| files.len() > 1);
    let included = !self.excluded.contains(&change.path);
    // The file name first, then its folder in a smaller, secondary color; a renamed file shows where it was before the folder. Both
    // are cut with an ellipsis by the row's width.
    let name = change.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = change.path.parent().map(|parent| parent.display().to_string()).filter(|parent| !parent.is_empty());
    let detail = match (&change.from, folder) {
      (Some(from), Some(folder)) => Some(format!("{folder}  ← {}", from.display())),
      (Some(from), None) => Some(format!("← {}", from.display())),
      (None, folder) => folder,
    };
    h_flex()
      .id(SharedString::from(format!("change-row-{}", change.path.display())))
      .when(width.is_zero(), |row| row.w_full())
      .when(!width.is_zero(), |row| row.w(width))
      .min_w_0()
      .overflow_hidden()
      .h(height)
      .gap_1p5()
      .px_3()
      .when(!last || self.all_changes_open, |row| row.border_b_1())
      .border_color(crate::theme::row_divider(&palette))
      .items_center()
      // A chosen row is blue, and a little deeper under the pointer.
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(Checkbox::new(SharedString::from(format!("include-{}", change.path.display()))).checked(included).on_click(cx.listener({
        let file = file.clone();
        move |this, checked: &bool, _, cx| {
          if *checked {
            this.excluded.remove(&file);
          } else {
            this.excluded.insert(file.clone());
          }
          cx.notify();
        }
      })))
      .child(
        h_flex()
          .id(SharedString::from(format!("change-{}", change.path.display())))
          .flex_1()
          .min_w_0()
          .gap_1p5()
          .items_center()
          .cursor_pointer()
          .child(
            // One path, the file name last, cut when the row is narrow; a renamed file shows where it was before. The room is
            // the row less its padding, the checkbox, the status icon and the gaps.
            h_flex()
              .flex_1()
              .min_w_0()
              .gap_2()
              .items_baseline()
              .child(
                Label::new(name)
                  .text_size(crate::components::CHANGE_PATH_FONT_SIZE)
                  .font_weight(FontWeight::MEDIUM)
                  .flex_none()
                  .max_w_3_4()
                  .truncate(),
              )
              .children(
                detail.map(|detail| Label::new(detail).flex_1().min_w_0().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate()),
              ),
          )
          // A fully staged file is committed like any ticked one, so only a file staged in part is marked.
          .when(change.staged && change.unstaged, |row| {
            row.child(Label::new("Partially Staged").text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          })
          .child(Icon::empty().path(change_kind_icon(change.kind)).size_4().flex_none().text_color(kind_color(change.kind, &palette)))
          .on_click(cx.listener({
            let file = file.clone();
            // A double click opens the file itself, in the editor with the Explorer; one click shows its diff.
            move |this, event: &ClickEvent, window, cx| {
              let modifiers = event.modifiers();
              if modifiers.secondary(cx) {
                this.toggle_change_choice(file.clone(), cx);
              } else if modifiers.shift {
                this.extend_change_choice(file.clone(), cx);
              } else if event.click_count() >= 2 {
                this.open_change_in_editor(&file, window, cx);
              } else {
                this.chosen_changes.clear();
                this.choice_anchor = Some(file.clone());
                this.open_change(file.clone(), cx);
              }
            }
          })),
      )
      .context_menu({
        let (workspace, deleted) = (workspace.clone(), change.kind == ws_git::ChangeKind::Deleted);
        let root = root.clone();
        let busy = self.committing || self.discarding;
        let ignore_folder = file.parent().map(|parent| parent.display().to_string()).filter(|parent| !parent.is_empty());
        let ignore_extension = file.extension().map(|extension| extension.to_string_lossy().into_owned());
        move |menu, _, _| {
          if let Some(files) = &chosen {
            return Self::chosen_menu(menu, &workspace, files, busy);
          }
          let ignore_workspace = workspace.clone();
          let ignore_file = file.clone();
          let (ignore_folder, ignore_extension) = (ignore_folder.clone(), ignore_extension.clone());
          let (open_workspace, open_file) = (workspace.clone(), file.clone());
          let (discard_workspace, discard_file) = (workspace.clone(), file.clone());
          let (finder_root, finder_file) = (root.clone(), file.clone());
          let copy_path = file.to_string_lossy().into_owned();
          menu
            .item(
              PopupMenuItem::new("Open in Editor")
                .icon(Icon::empty().path("icons/file-pen-line.svg"))
                .disabled(deleted)
                .on_click(move |_, window, cx| open_workspace.update(cx, |this, cx| this.open_change_in_editor(&open_file, window, cx))),
            )
            .item(
              PopupMenuItem::new(if deleted { "Open Containing Folder" } else { crate::components::REVEAL_LABEL })
                .icon(Icon::empty().path("icons/folder-open.svg"))
                .on_click(move |_, window, cx| Self::show_change_in_finder(finder_root.clone(), finder_file.clone(), window, cx)),
            )
            .item(
              PopupMenuItem::new("Copy Relative Path")
                .icon(Icon::empty().path("icons/copy.svg"))
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()))),
            )
            .separator()
            .item(PopupMenuItem::new("Ignore File (Add to .gitignore)").icon(Icon::empty().path("icons/eye-off.svg")).on_click({
              let (workspace, pattern) = (ignore_workspace.clone(), format!("/{}", ignore_file.display()));
              move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![pattern.clone()], window, cx))
            }))
            .when_some(ignore_folder, |menu, folder| {
              let workspace = ignore_workspace.clone();
              menu.item(
                PopupMenuItem::new("Ignore Folder (Add to .gitignore)")
                  .icon(Icon::empty().path("icons/eye-off.svg"))
                  .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![format!("/{folder}/")], window, cx))),
              )
            })
            .when_some(ignore_extension, |menu, extension| {
              let workspace = ignore_workspace.clone();
              menu.item(
                PopupMenuItem::new(format!("Ignore All .{extension} Files (Add to .gitignore)"))
                  .icon(Icon::empty().path("icons/eye-off.svg"))
                  .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![format!("*.{extension}")], window, cx))),
              )
            })
            .separator()
            .item(PopupMenuItem::new("Discard Changes…").icon(Icon::empty().path("icons/trash.svg")).disabled(busy).on_click(move |_, window, cx| {
              discard_workspace.update(cx, |this, cx| this.confirm_discard_changes(vec![discard_file.clone()], window, cx))
            }))
        }
      })
  }

  /// Lay out Git's Changes or History controls for the active sidebar.
  pub(super) fn render_git(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let palette = colors(cx);
    let git = self.git.as_ref()?;
    self.projects.active.as_ref()?;
    // A failed status read is not "No changes": say that the state is unknown, and show the last list as stale when there is one.
    let changed = match (git.changed(), git.status_error.is_some()) {
      (0, true) => "Status unavailable".to_string(),
      (count, true) => format!("{count} changed files (last known)"),
      (0, false) => "No changes".to_string(),
      (1, false) => "1 changed file".to_string(),
      (count, false) => format!("{count} changed files"),
    };
    let chosen = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).count();
    let workspace = cx.entity();
    // Only the rows in view are built: a project can have thousands of changed files.
    let query = self.changes_filter.read(cx).value().trim().to_lowercase();
    let shown = self.visible_changes(&query).len();
    let height = self.change_row_height(window.rem_size());
    // Keep rows visible during discard and commit so the current changes stay readable until status is refreshed.
    let waiting = self.switching_branch.is_some() || self.settling.is_some();
    let changes_list = v_virtual_list(workspace.clone(), "git-changes", self.change_sizes(shown, height), move |this, range, _, cx| {
      let query = this.changes_filter.read(cx).value().trim().to_lowercase();
      let all = this.visible_changes(&query);
      let total = all.len();
      let first = range.start;
      let changes: Vec<ws_git::Change> = all.get(range).map(|rows| rows.iter().map(|change| (*change).clone()).collect()).unwrap_or_default();
      let width = this.changes_scroll.bounds().size.width;
      changes.iter().enumerate().map(|(offset, change)| this.change_row(change, width, height, first + offset + 1 == total, cx)).collect()
    })
    .track_scroll(&self.changes_scroll);
    let summary_filled = !self.commit_summary.read(cx).value().trim().is_empty();
    let partial_count = git.changes.iter().filter(|change| change.staged && change.unstaged).count();
    // Both commit buttons share the repository and message requirements; each checks its own file selection.
    let commit_blocked = !summary_filled
      || self.stage_task.is_some()
      || self.committing
      || self.discarding
      || git.operation != ws_git::Operation::Idle
      || self.merge_task.is_some();
    let commit_ready = chosen > 0 && !commit_blocked;
    let label = match chosen {
      1 => format!("Commit 1 file to {}", git.branch),
      count => format!("Commit {count} files to {}", git.branch),
    };
    let commit_box = v_flex()
      .flex_none()
      .gap_1p5()
      .px_3()
      .py_2()
      .border_t_1()
      .border_color(palette.border)
      .bg(palette.rail)
      .child(Input::new(&self.commit_summary).bg(palette.background).border_color(palette.border))
      .child(
        div()
          .relative()
          .child(crate::components::soft_textarea(&self.commit_description, cx).h(rems(4.5)).bg(palette.background).border_color(palette.border))
          .children(self.commit_generate_control(chosen, cx)),
      )
      .when(partial_count > 0, |area| {
        area.child(
          Button::new("commit-staged")
            .small()
            .w_full()
            .loading(self.committing)
            .label(format!("Commit Staged ({})", git.changes.iter().filter(|change| change.staged).count()))
            .disabled(commit_blocked)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::CommitStagedChanges), cx)),
        )
      })
      .child(
        div()
          .id("commit-wrapper")
          .w_full()
          .child(
            Button::new("commit")
              // Keep the ready state solid blue before the pointer reaches the button.
              .custom(
                ButtonCustomVariant::new(cx)
                  .color(palette.accent_hover)
                  .foreground(palette.on_accent)
                  .hover(palette.accent_hover)
                  .active(palette.accent_hover),
              )
              .when(commit_ready, |button| button.bg(palette.accent_hover).text_color(palette.on_accent))
              .small()
              .w_full()
              .loading(self.committing)
              .label(label)
              .disabled(!commit_ready)
              .on_click(cx.listener(|this, _, window, cx| this.commit_changes(window, cx))),
          )
          .context_menu({
            let workspace = workspace.clone();
            let disabled = self.committing || self.discarding || git.operation != ws_git::Operation::Idle || self.merge_task.is_some();
            let root = self.projects.active.clone().unwrap_or_default();
            move |menu, window, cx| {
              let (amend_workspace, author_workspace, author_root) = (workspace.clone(), workspace.clone(), root.clone());
              menu
                .item(
                  PopupMenuItem::new("Amend Last Commit")
                    .icon(Icon::empty().path("icons/undo-2.svg"))
                    .disabled(disabled)
                    .on_click(move |_, window, cx| amend_workspace.update(cx, |this, cx| this.amend_commit(window, cx))),
                )
                .submenu("Add Co-author", window, cx, move |submenu, _, _| {
                  let people = ws_git::recent_authors(&author_root, 500, 12);
                  if people.is_empty() {
                    return submenu.item(PopupMenuItem::new("No other authors in this repository").disabled(true));
                  }
                  people.into_iter().fold(submenu, |submenu, (name, email)| {
                    let (workspace, label) = (author_workspace.clone(), format!("{name} <{email}>"));
                    submenu.item(
                      PopupMenuItem::new(label)
                        .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.add_co_author(&name, &email, window, cx))),
                    )
                  })
                })
            }
          }),
      )
      // A commit that waits to be pushed can be taken back: its changes return to Changes and its message to the box above.
      .when(git.status().1, |area| {
        area.child(
          Button::new("undo-last-commit")
            .small()
            .ghost()
            .w_full()
            .icon(Icon::empty().path("icons/undo-2.svg"))
            .label("Undo")
            .tooltip("Take back the last commit, keeping its changes")
            .disabled(self.committing || self.discarding || git.operation != ws_git::Operation::Idle || self.merge_task.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.undo_last_commit(window, cx))),
        )
      });
    let tabs = TabBar::new("git-view-tabs")
      .underline()
      .selected_index(usize::from(self.git_view == GitView::History))
      .on_click(cx.listener(|this, index: &usize, _, cx| this.set_git_view(if *index == 1 { GitView::History } else { GitView::Changes }, cx)))
      .children([
        Tab::new()
          .cursor_pointer()
          .flex_1()
          .justify_center()
          .label("Changes")
          .when(git.changed() > 0, |tab| tab.suffix(count_badge(git.changed(), cx))),
        Tab::new().cursor_pointer().flex_1().justify_center().label("History"),
      ]);
    let body = match self.git_view {
      GitView::Changes => v_flex()
        .flex_1()
        .min_h_0()
        .child(
          v_flex()
            .flex_none()
            .justify_center()
            .px_3()
            .when(self.all_changes_open, |row| row.h_9())
            .when(!self.all_changes_open, |row| row.py_2())
            .child(crate::components::soft_input(&self.changes_filter, cx).when(self.all_changes_open, |input| input.small()).bg(palette.background)),
        )
        .child(
          h_flex()
            .id("changes-header")
            .justify_between()
            .px_3()
            .when(self.all_changes_open, |row| row.flex_none().h_7())
            .when(!self.all_changes_open, |row| row.py_1())
            .border_b_1()
            .border_color(palette.border)
            .child(
              Checkbox::new("include-all-changes")
                .label(changed)
                .checked(git.changed() > 0 && chosen == git.changed())
                .indeterminate(chosen > 0 && chosen < git.changed())
                .disabled(git.changed() == 0)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                  if let Some(git) = &this.git {
                    for change in &git.changes {
                      if *checked {
                        this.excluded.remove(&change.path);
                      } else {
                        this.excluded.insert(change.path.clone());
                      }
                    }
                    cx.notify();
                  }
                })),
            )
            .child(
              Button::new("toggle-all-changes")
                .ghost()
                .xsmall()
                .selected(self.all_changes_open)
                .disabled(git.changes.is_empty() && !self.all_changes_open)
                .icon(Icon::empty().path("icons/layout-list.svg").size_4())
                .accessibility_label(if self.all_changes_open { "Close all changes" } else { "Show all changes" })
                .tooltip(if self.all_changes_open { "Close all changes" } else { "Show all changes" })
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleAllChanges), cx)),
            )
            .context_menu({
              let disabled = git.changes.is_empty() || self.committing || self.discarding;
              move |menu, _, _| {
                let workspace = workspace.clone();
                menu.item(PopupMenuItem::new("Discard All Changes…").icon(Icon::empty().path("icons/trash.svg")).disabled(disabled).on_click(
                  move |_, window, cx| {
                    workspace.update(cx, |this, cx| {
                      if let Some(git) = &this.git {
                        let files = git.changes.iter().map(|change| change.path.clone()).collect();
                        this.confirm_discard_changes(files, window, cx);
                      }
                    });
                  },
                ))
              }
            }),
        )
        .child(
          div()
            .relative()
            .flex_1()
            .min_h_0()
            .key_context("ChangesList")
            .track_focus(&self.changes_focus)
            .when(waiting, |area| area.child(crate::components::skeleton_list(8)))
            .when(git.changed() > 0 && !waiting, |list| {
              // The scrollbar has a column of its own beside the list, so that it never covers the status icons of the rows; it is there
              // only while the rows overflow.
              list.child(v_flex().size_full().child(crate::components::scrolling_row(
                changes_list,
                &self.changes_scroll,
                "changes-scrollbar",
                &cx.entity(),
                cx,
              )))
            }),
        )
        .child(commit_box)
        .into_any_element(),
      GitView::History => v_flex().flex_1().min_h_0().pt_2().child(self.render_history(cx)).into_any_element(),
    };
    Some(
      v_flex()
        .size_full()
        // Match the branch bar, review toolbar and diff controls across the split.
        .child(
          v_flex()
            .id("git-view-header")
            .test_support()
            .flex_none()
            .justify_center()
            .px_3()
            .when(self.all_changes_open && self.git_view == GitView::Changes, |row| row.h_12())
            .child(tabs),
        )
        .child(body),
    )
  }
}
