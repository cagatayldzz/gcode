//! Favorite projects, Git toolbar, history and compare views.

use super::*;
use crate::{SelectNextRow, SelectPreviousRow};
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::ElementExt as _;

/// The fixed height of a line in the Changes list: the virtualized list needs every row's height before it draws.
/// How long a project tab takes to glide to its place after a swap.
pub(super) const TAB_SLIDE: Duration = Duration::from_millis(180);

const COMPACT_CHANGE_ROW_HEIGHT: Pixels = px(28.);

/// How far an avatar of a commit's co-author reaches over the one before it.
const AVATAR_OVERLAP: Rems = rems(-0.4);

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

  /// Lay out favorite projects in the title band and attach their switch controls.
  pub(super) fn render_favorite_projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let workspace = cx.entity();
    // Favorites come first in their saved order; the open project that is outside favorites, the most recently opened, comes last.
    let open = self.projects.active.as_ref();
    let unstarred = self.projects.projects.iter().find(|project| !project.favorite && open == Some(&project.path));
    let mut tabs: Vec<_> = self
      .projects
      .favorites()
      .chain(unstarred)
      .map(|project| {
        let starred = project.favorite;
        let path = project.path.clone();
        let selected = self.projects.active.as_ref() == Some(&path);
        let look = avatar_look(project, selected, cx);
        // The simulator can preview each indicator independently without changing a repository or starting a command.
        let simulated = ws_simulations::is_active(cx) && selected;
        let status = if simulated {
          Some(ProjectStatus { changed: usize::from(self.simulation_project_marks[0]), push: self.simulation_project_marks[1] })
        } else {
          self.status_of(&path)
        };
        let terminal_active = if simulated { self.simulation_project_marks[2] } else { self.project_has_terminal_activity(&path, cx) };
        let workspace = workspace.clone();
        let held = self.dragged_tab.as_ref() == Some(&path) && cx.has_active_drag();
        let picked_up = workspace.clone();
        let picked = path.clone();
        let target = path.clone();
        let swapper = workspace.clone();
        let menu_workspace = workspace.clone();
        let menu_path = path.clone();
        let bounds_slot = self.tab_bounds.clone();
        let slide = self.tab_slides.get(&path).copied();
        let bounds_key = path.clone();
        let outline = theme.primary;
        // The tab shows the project's icon, when it has one, and its name; the marks of its status follow the name.
        let button = project_bar_button(SharedString::from(format!("favorite-project-{}", path.display())), selected, cx)
          .h_10()
          // Keep the tab width stable when the active project changes.
          .px_3()
          // The tabs are square blocks, selected or hovered.
          .rounded_none()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .when_some(look.icon.clone(), |row, icon| {
                row.child(Icon::empty().path(icon).size_5().text_color(if selected { palette.explorer_selected_text } else { look.text }))
              })
              .child(
                Label::new(project.name())
                  .when(selected, |label| label.text_color(palette.explorer_selected_text))
                  .min_w_0()
                  .font_weight(FontWeight::SEMIBOLD)
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis(),
              )
              // Keep status indicators together with consistent spacing beside the project name.
              .child(
                h_flex()
                  .items_center()
                  .gap_1()
                  .children(project_status_marks("favorite", &path, status.as_ref(), false, cx))
                  .when(terminal_active, |row| row.child(terminal_activity_icon(cx))),
              ),
          )
          .when(terminal_active, |button| button.tooltip("Terminal command running"))
          .on_click({
            let path = path.clone();
            move |_, window, cx| workspace.update(cx, |this, cx| this.select_project(path.clone(), window, cx))
          });
        // Dragging a tab past the middle of its neighbor swaps them at once, like the tabs of a browser.
        let tab = div()
          .id(SharedString::from(format!("favorite-drag-{}", path.display())))
          .relative()
          .on_prepaint(move |bounds, _, _| {
            bounds_slot.borrow_mut().insert(bounds_key.clone(), bounds);
          })
          // The tab itself slides along the bar, so nothing follows the pointer up or down. The tab that is held gets an outline.
          .when(held, |tab| tab.child(div().absolute().inset_0().border_1().border_color(outline)))
          .on_drag(DraggedProjectTab(path.clone()), move |_, _, _, cx| {
            picked_up.update(cx, |this, _| this.dragged_tab = Some(picked.clone()));
            cx.new(|_| NoDragPreview)
          })
          .on_drag_move::<DraggedProjectTab>(move |event, _, cx| {
            // The tabs touch each other, so a swap leaves no gap to account for.
            let gap = px(0.);
            let center = event.bounds.center().x;
            let dragged = event.drag(cx).0.clone();
            if dragged == target || !event.bounds.contains(&event.event.position) {
              return;
            }
            let pointer = event.event.position.x;
            // Only swap once the pointer has crossed the middle of the target, toward the side the dragged tab came from.
            let _ = center;
            let (dragged, target) = (dragged, target.clone());
            swapper.update(cx, |this, cx| {
              let position = |path: &Path| this.projects.projects.iter().position(|project| project.path == path);
              let starred = |path: &Path| this.projects.projects.iter().any(|project| project.path == path && project.favorite);
              // The tab of an open project that is not starred has no place among the starred ones.
              if !starred(&dragged) || !starred(&target) {
                return;
              }
              if let (Some(from), Some(to)) = (position(&dragged), position(&target)) {
                let crossed = if from < to { pointer > center } else { pointer < center };
                if crossed {
                  this.swap_projects(&dragged, &target, gap, cx);
                }
              }
            });
          })
          .child(button)
          .context_menu(move |menu, _, _| {
            let (workspace, path) = (menu_workspace.clone(), menu_path.clone());
            menu.item(
              PopupMenuItem::new(if starred { "Remove from favorites" } else { "Add to favorites" })
                .icon(Icon::empty().path("icons/star.svg"))
                .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.toggle_favorite(&path, window, cx))),
            )
          });
        // After a swap the tab starts where it was and glides to its place.
        match slide {
          Some((shift, swap)) => tab
            .with_animation(
              SharedString::from(format!("favorite-slide-{}-{swap}", path.display())),
              Animation::new(TAB_SLIDE).with_easing(ease_out_quint()),
              move |tab, delta| tab.left(px(shift * (1. - delta))),
            )
            .into_any_element(),
          None => tab.into_any_element(),
        }
      })
      .collect();
    // Separate the temporary tab, which comes last, from the favorites only when both are present.
    if unstarred.is_some() && tabs.len() > 1 {
      let last = tabs.len() - 1;
      tabs.insert(last, Separator::vertical().w_px().h_5().flex_none().color(palette.border).into_any_element());
    }
    tabs
  }

  /// The left rail keeps the activity buttons at the top and the update, log and profile controls at the bottom.
  pub(super) fn render_project_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    v_flex()
      .h_full()
      .flex_none()
      .w(PROJECT_RAIL_WIDTH)
      .items_center()
      .bg(palette.rail)
      .border_r_1()
      .border_color(palette.border)
      .pb_2()
      .gap_2()
      // A long list of extension buttons scrolls independently so the profile stays reachable.
      .child(div().id("activity-buttons").flex_1().min_h_0().w_full().overflow_y_scroll().child(self.render_activity_row(cx)))
      // Keep the update visible below the scrollable activities and above the profile.
      .child(
        v_flex()
          .flex_none()
          .items_center()
          .gap_1()
          .children(self.render_update_button(cx))
          .children(self.render_activity_button(cx))
          .child(self.render_profile_picker(cx)),
      )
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
        // A way out of a transfer that hangs or was started by mistake.
        .children(self.remote_work_here().map(|work| {
          let cancel = work.cancel.clone();
          Button::new("cancel-sync")
            .ghost()
            .h_12()
            .rounded_none()
            .icon(IconName::Close)
            .tooltip("Cancel")
            .accessibility_label("Cancel the transfer")
            .on_click(move |_, _, _| cancel.cancel())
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
    let changed = match git.changed() {
      0 => "No changes".to_string(),
      1 => "1 changed file".to_string(),
      count => format!("{count} changed files"),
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
