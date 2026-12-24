//! The Git toolbar and the Changes list.

use super::*;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use crate::{SelectNextRow, SelectPreviousRow};
use gpui_kit::component::menu::PopupMenuItem;

/// The fixed height of a line in the Changes list: the virtualized list needs every row's height before it draws.
const COMPACT_CHANGE_ROW_HEIGHT: Pixels = px(28.);

impl Workspace {
  /// Resolve the shared row height used by the Changes list and its scroll logic.
  pub(super) fn change_row_height(&self, rem_size: Pixels) -> Pixels {
    if self.all_changes_open {
      crate::all_changes::first_file_header_height(rem_size)
    } else {
      COMPACT_CHANGE_ROW_HEIGHT
    }
  }

  /// The row sizes of the Changes list, rebuilt when the count or height changes.
  pub(super) fn change_sizes(&self, count: usize, height: Pixels) -> Rc<Vec<Size<Pixels>>> {
    let mut cached = self.change_sizes.borrow_mut();
    if cached.len() != count || cached.first().is_some_and(|size| size.height != height) {
      *cached = Rc::new(vec![size(px(0.), height); count]);
    }
    cached.clone()
  }

  /// The files of the rows that are shown, in their order.
  fn visible_changes(&self, query: &str) -> Vec<&ws_git::Change> {
    self
      .change_rows(query)
      .into_iter()
      .filter_map(|row| match row {
        git_panel::ChangeRow::File(change) => Some(change),
        git_panel::ChangeRow::Folder(_) => None,
      })
      .collect()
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
        // In the tree view folder rows sit between the files.
        let row = self
          .change_rows(&query)
          .iter()
          .position(|row| matches!(row, git_panel::ChangeRow::File(change) if change.path == paths[index]))
          .unwrap_or(index);
        self.chosen_changes.clear();
        self.choice_anchor = Some(paths[index].clone());
        self.open_change(paths[index].clone(), cx);
        // Scrolls only when the row is out of view, so that the list does not jump on every key.
        let (viewport, offset) = (self.changes_scroll.bounds().size.height, -self.changes_scroll.base_handle().offset().y);
        let height = self.change_row_height(window.rem_size());
        let (top, bottom) = (height * row as f32, height * (row + 1) as f32);
        if top < offset {
          self.changes_scroll.scroll_to_item(row, ScrollStrategy::Top);
        } else if bottom > offset + viewport {
          self.changes_scroll.scroll_to_item(row, ScrollStrategy::Bottom);
        }
      }
      GitView::Graph => {
        let current = self.selected_commit.as_ref().and_then(|selected| self.history.iter().position(|commit| commit.id == *selected));
        let Some(index) = next(current, self.history.len()) else { return };
        self.select_commit(self.history[index].id.clone(), cx);
        self.reveal_history_commit(index);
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
  fn chosen_menu(menu: crate::menu::Menu, workspace: &Entity<Self>, files: &[PathBuf], busy: bool) -> crate::menu::Menu {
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
      .item(
        PopupMenuItem::new(trf("renderGitDiscardCountSelectedChanges", &[&count]))
          .icon(Icon::empty().path("icons/trash.svg"))
          .disabled(busy)
          .on_click(move |_, window, cx| {
            discard.update(cx, |this, cx| {
              this.confirm_discard_changes(discard_files.clone(), window, cx);
              this.chosen_changes.clear();
            })
          }),
      )
      .separator()
      .item(PopupMenuItem::new(trf("renderGitIgnoreCountSelectedFilesAddTo", &[&count])).icon(Icon::empty().path("icons/eye-off.svg")).on_click(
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
          PopupMenuItem::new(trf("renderGitIgnoreAllExtensionFilesAddTo", &[&extension]))
            .icon(Icon::empty().path("icons/eye-off.svg"))
            .on_click(move |_, window, cx| ignore_extension.update(cx, |this, cx| this.ignore_patterns(vec![format!("*.{extension}")], window, cx))),
        )
      })
      .separator()
      .item(PopupMenuItem::new(tr("renderGitIncludeSelectedFiles")).icon(Icon::empty().path("icons/check.svg")).on_click(move |_, _, cx| {
        include.update(cx, |this, cx| {
          for file in &include_files {
            this.excluded.remove(file);
          }
          cx.notify();
        })
      }))
      .item(PopupMenuItem::new(tr("renderGitExcludeSelectedFiles")).icon(Icon::empty().path("icons/x.svg")).on_click(move |_, _, cx| {
        exclude.update(cx, |this, cx| {
          this.excluded.extend(exclude_files.iter().cloned());
          cx.notify();
        })
      }))
      .separator()
      .item(
        PopupMenuItem::new(tr("renderGitCopyRelativePaths"))
          .icon(Icon::empty().path("icons/copy.svg"))
          .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
      )
  }

  /// A virtualized Changes row takes its height from the list and uses the list's width: a virtual list lays its rows out
  /// at their content width, so a percentage would leave short rows narrow and long ones unclipped.
  pub(super) fn change_row(&self, change: &ws_git::Change, width: Pixels, height: Pixels, last: bool, cx: &mut Context<Self>) -> impl IntoElement {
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
    // The file name alone, also when another changed file has it too: the whole path is told under the pointer, and the tree shows
    // the folders.
    let name = change.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let told = SharedString::from(change.path.display().to_string());
    let counts = self.line_counts.get(&change.path).copied();
    // A renamed file also shows where it was.
    let detail = change.from.as_ref().map(|from| format!("← {}", from.display()));
    h_flex()
      .id(SharedString::from(format!("change-row-{}", change.path.display())))
      .when(width.is_zero(), |row| row.w_full())
      .when(!width.is_zero(), |row| row.w(width))
      .min_w_0()
      .overflow_hidden()
      .h(height)
      .gap_1p5()
      .px_3()
      .when(self.git_tree && change.path.parent().is_some_and(|parent| !parent.as_os_str().is_empty()), |row| row.pl_6())
      .when(!last || self.all_changes_open, |row| row.border_b_1())
      .border_color(crate::theme::row_divider(&palette))
      .items_center()
      // A chosen row is blue, and a little deeper under the pointer.
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(
        Checkbox::new(SharedString::from(format!("include-{}", change.path.display())))
          .accessibility_label(trf("renderGitIncludeInTheCommit", &[&change.path.display()]))
          .checked(included)
          .on_click(cx.listener({
            let file = file.clone();
            move |this, checked: &bool, _, cx| {
              if *checked {
                this.excluded.remove(&file);
              } else {
                this.excluded.insert(file.clone());
              }
              cx.notify();
            }
          })),
      )
      .child(
        h_flex()
          .id(SharedString::from(format!("change-{}", change.path.display())))
          .flex_1()
          .min_w_0()
          .gap_1p5()
          .items_center()
          .cursor_pointer()
          .tooltip(move |window, cx| Tooltip::new(told.clone()).build(window, cx))
          .child(
            // The name, cut when the row is narrow, and after it where a renamed file was. The room is the row less its padding,
            // the checkbox, the status icon and the gaps.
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
            row.child(Label::new(tr("renderGitPartiallyStaged")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          })
          .children(counts.map(|(added, removed)| {
            h_flex()
              .flex_none()
              .gap_1()
              .text_size(FONT_SIZE_SM)
              .child(div().text_color(palette.new).child(format!("+{added}")))
              .child(div().text_color(palette.deleted).child(format!("-{removed}")))
          }))
          .child(div().flex_none().w_3().font_weight(FontWeight::BOLD).text_color(kind_color(change.kind, &palette)).child(change.kind.mark()))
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
      .native_context_menu(
        {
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
                PopupMenuItem::new(tr("renderGitOpenInEditor"))
                  .icon(Icon::empty().path("icons/file-pen-line.svg"))
                  .disabled(deleted)
                  .on_click(move |_, window, cx| open_workspace.update(cx, |this, cx| this.open_change_in_editor(&open_file, window, cx))),
              )
              .item(
                PopupMenuItem::new(if deleted { tr("renderGitOpenContainingFolder") } else { tr(crate::components::REVEAL_LABEL) })
                  .icon(Icon::empty().path("icons/folder-open.svg"))
                  .on_click(move |_, window, cx| Self::show_change_in_finder(finder_root.clone(), finder_file.clone(), window, cx)),
              )
              .item(
                PopupMenuItem::new(tr("commonCopyRelativePath2"))
                  .icon(Icon::empty().path("icons/copy.svg"))
                  .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()))),
              )
              .separator()
              .item(PopupMenuItem::new(tr("renderGitIgnoreFileAddToGitignore")).icon(Icon::empty().path("icons/eye-off.svg")).on_click({
                let (workspace, pattern) = (ignore_workspace.clone(), format!("/{}", ignore_file.display()));
                move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![pattern.clone()], window, cx))
              }))
              .when_some(ignore_folder, |menu, folder| {
                let workspace = ignore_workspace.clone();
                menu.item(
                  PopupMenuItem::new(tr("renderGitIgnoreFolderAddToGitignore"))
                    .icon(Icon::empty().path("icons/eye-off.svg"))
                    .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![format!("/{folder}/")], window, cx))),
                )
              })
              .when_some(ignore_extension, |menu, extension| {
                let workspace = ignore_workspace.clone();
                menu.item(
                  PopupMenuItem::new(trf("renderGitIgnoreAllExtensionFilesAddTo", &[&extension]))
                    .icon(Icon::empty().path("icons/eye-off.svg"))
                    .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.ignore_patterns(vec![format!("*.{extension}")], window, cx))),
                )
              })
              .separator()
              .item(PopupMenuItem::new(tr("renderGitDiscardChanges")).icon(Icon::empty().path("icons/trash.svg")).disabled(busy).on_click(
                move |_, window, cx| discard_workspace.update(cx, |this, cx| this.confirm_discard_changes(vec![discard_file.clone()], window, cx)),
              ))
          }
        },
        cx,
      )
  }
}
