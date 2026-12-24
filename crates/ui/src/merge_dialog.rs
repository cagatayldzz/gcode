//! The file-by-file controls for a pending Git merge.

use crate::components::CenteredModal as _;
use crate::menu::MenuButton as _;
use crate::merge_compare::MergeCompare;
use crate::strings::{tr, trf};
use crate::{theme::colors, ToggleTerminal};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};
use ws_git::{MergeSide, MergeState};

/// Reports a state change from the merge dialog to the workspace.
pub(crate) enum MergeEvent {
  Completed,
  Aborted,
  /// Close the dialog and open a conflicted file (relative to the repository) in the editor. The merge stays in progress.
  OpenFile(SharedString),
}

/// Identifies the action requested for the active merge.
enum Operation {
  Refresh,
  Choose(String, MergeSide),
  /// Takes the same side for several files at once.
  ChooseAll(Vec<String>, MergeSide),
  Undo(String),
  Finish(bool),
}

/// Shows unresolved files and owns the task that updates the merge.
pub(crate) struct MergeDialog {
  root: PathBuf,
  /// Expose the repository path whose merge this dialog represents.
  source: SharedString,
  state: MergeState,
  paths: BTreeMap<String, Option<MergeSide>>,
  /// Files resolved by taking the side that has no such file, so the file is deleted.
  deleted: std::collections::HashSet<String>,
  task: Option<Task<()>>,
}

impl EventEmitter<MergeEvent> for MergeDialog {}

impl MergeDialog {
  /// Bind the conflict view to the repository and merge that caused it to open.
  pub fn new(root: PathBuf, source: SharedString, state: MergeState) -> Self {
    let paths = state.files.iter().map(|file| (file.path.clone(), None)).collect();
    Self { root, source, state, paths, deleted: Default::default(), task: None }
  }

  /// Expose the repository path whose merge this dialog represents.
  pub fn source(&self) -> &SharedString {
    &self.source
  }

  /// Check whether a newly observed state belongs in the existing dialog.
  pub fn same_merge(&self, state: &MergeState) -> bool {
    self.state.same_merge(state)
  }

  /// Replace the conflict list with the current merge state.
  pub fn set_state(&mut self, state: MergeState, cx: &mut Context<Self>) {
    for file in &state.files {
      self.paths.insert(file.path.clone(), None);
    }
    self.state = state;
    cx.notify();
  }

  /// Reload conflict status while retaining the identity of the merge.
  pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.run(Operation::Refresh, window, cx);
  }

  /// Apply a merge action in the background and report its result.
  fn run(&mut self, operation: Operation, window: &mut Window, cx: &mut Context<Self>) {
    if self.task.is_some() {
      return;
    }
    let (state, root) = (self.state.clone(), self.root.clone());
    let work = cx.background_executor().spawn(async move {
      let result = match &operation {
        Operation::Refresh => state.refresh(&root).map(Some),
        Operation::Choose(file, side) => state.resolve(&root, file, *side).map(Some),
        Operation::ChooseAll(files, side) => files.iter().try_fold(state.clone(), |current, file| current.resolve(&root, file, *side)).map(Some),
        Operation::Undo(file) => state.undo(&root, file).map(Some),
        Operation::Finish(abort) => state.finish(&root, *abort).map(|()| None),
      };
      (operation, result)
    });
    self.task = Some(cx.spawn_in(window, async move |this, cx| {
      let (operation, result) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.task = None;
        match result {
          Ok(Some(state)) => {
            if let Operation::ChooseAll(files, side) = &operation {
              for file in files {
                this.deleted.remove(file);
                this.paths.insert(file.clone(), Some(*side));
              }
            }
            if let Operation::Choose(file, side) = operation {
              let kept =
                this
                  .state
                  .files
                  .iter()
                  .find(|found| found.path == file)
                  .map(|found| if side == MergeSide::Current { found.ours } else { found.theirs });
              if kept == Some(false) {
                this.deleted.insert(file.clone());
              } else {
                this.deleted.remove(&file);
              }
              this.paths.insert(file, Some(side));
            }
            this.set_state(state, cx);
          }
          Ok(None) => {
            let aborted = matches!(operation, Operation::Finish(true));
            cx.emit(if aborted { MergeEvent::Aborted } else { MergeEvent::Completed });
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Ask for confirmation before aborting the current merge.
  fn confirm_abort(&self, window: &mut Window, cx: &mut Context<Self>) {
    let dialog = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let dialog = dialog.clone();
      alert
        .centered_modal()
        .title(tr("mergeDialogAbortThisMerge"))
        .description(tr("mergeDialogTheRepositoryWillReturnToIts"))
        .confirm()
        .ok_text(tr("mergeDialogAbortMerge"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          let _ = dialog.update(cx, |this, cx| this.run(Operation::Finish(true), window, cx));
          true
        })
    });
  }

  /// Draw one conflict with the side-selection actions available for it.
  fn file_row(&self, path: &str, chosen: Option<MergeSide>, cx: &mut Context<Self>) -> impl IntoElement {
    let file = self.state.files.iter().find(|file| file.path == path);
    let busy = self.task.is_some();
    let palette = colors(cx);
    let (detail, color) = if let Some(file) = file {
      (trf("mergeDialogConflictS", &[&file.conflicts, &(if file.conflicts == 1 { "" } else { "s" })]), palette.conflicted)
    } else {
      let detail = match chosen {
        Some(MergeSide::Current) => trf("mergeDialogUsing", &[&self.state.current_branch]),
        Some(MergeSide::Incoming) => trf("mergeDialogUsing", &[&self.source]),
        None => tr("mergeDialogResolved").into(),
      };
      (detail, palette.new)
    };
    let name: SharedString = path.to_owned().into();
    let menu_path = name.clone();
    let editor_path = name.clone();
    let undo_path = path.to_string();
    let review_path = name.clone();
    let workspace = self.root.clone();
    let view = cx.entity().downgrade();
    let sides = file.filter(|file| file.can_choose_side).map(|file| (file.ours, file.theirs));
    let branches = (self.state.current_branch.clone(), self.source.clone());
    let (directory, file_name) = match path.rsplit_once('/') {
      Some((directory, file_name)) => (Some(SharedString::from(format!("{directory}/"))), SharedString::from(file_name.to_owned())),
      None => (None, name.clone()),
    };
    let muted = cx.theme().muted_foreground;
    // A file one branch deleted and the other changed: nothing to merge, only a choice, made in a menu.
    let one_sided = sides.filter(|(ours, theirs)| ours != theirs).map(|(ours, _)| {
      let (current, incoming) = (branches.0.to_string(), branches.1.to_string());
      if ours {
        (MergeSide::Current, current, MergeSide::Incoming, incoming)
      } else {
        (MergeSide::Incoming, incoming, MergeSide::Current, current)
      }
    });
    let resolve = one_sided.clone().map(|(keep_side, keep_branch, drop_side, drop_branch)| {
      let (keep_view, drop_view) = (view.clone(), view.clone());
      let (keep_path, drop_path) = (menu_path.to_string(), menu_path.to_string());
      Button::new(SharedString::from(format!("merge-resolve-{name}")))
        .small()
        .outline()
        .label(tr("commonResolve"))
        .dropdown_caret(true)
        .disabled(busy)
        .native_dropdown_menu(move |menu, _, _| {
          let (keep_view, keep_path) = (keep_view.clone(), keep_path.clone());
          let (drop_view, drop_path) = (drop_view.clone(), drop_path.clone());
          menu
            .item(PopupMenuItem::new(trf("mergeDialogUseTheModifiedFileFromKeep", &[&keep_branch])).on_click(move |_, window, cx| {
              let _ = keep_view.update(cx, |this, cx| this.run(Operation::Choose(keep_path.clone(), keep_side), window, cx));
            }))
            .item(PopupMenuItem::new(trf("mergeDialogDoNotIncludeThisFileAs", &[&drop_branch])).on_click(move |_, window, cx| {
              let _ = drop_view.update(cx, |this, cx| this.run(Operation::Choose(drop_path.clone(), drop_side), window, cx));
            }))
        })
    });
    let note = match (&one_sided, chosen) {
      (Some((_, _, _, drop_branch)), _) if file.is_some() => Some((trf("mergeDialogFileDoesNotExistOnDrop", &[&drop_branch]), palette.conflicted)),
      (_, Some(side)) if file.is_none() => {
        let branch = if side == MergeSide::Current { self.state.current_branch.clone() } else { self.source.to_string() };
        let what = if self.deleted.contains(path) { tr("mergeDialogTheDeletedFile") } else { tr("mergeDialogTheFile") };
        Some((trf("mergeDialogUsingWhatFromBranch", &[&what, &branch]), palette.new))
      }
      _ => None,
    };
    let flat = file.is_none() || resolve.is_some();
    let status = if flat {
      Icon::new(IconName::File).size_4().flex_none().text_color(muted)
    } else if file.is_some() {
      Icon::empty().path("icons/triangle-alert.svg").size_4().flex_none().text_color(palette.conflicted)
    } else {
      Icon::new(IconName::Check).size_4().flex_none().text_color(palette.new)
    };
    // The buttons of a conflicted file: take one side whole, or edit it by hand.
    let actions = file.filter(|_| resolve.is_none()).map(|_| {
      let choose = sides.map(|(ours, theirs)| {
        [(MergeSide::Current, ours, branches.0.clone()), (MergeSide::Incoming, theirs, branches.1.to_string())].map(|(side, exists, branch)| {
          let view = view.clone();
          let choice = menu_path.to_string();
          let (label, tip) = if exists {
            (trf("mergeDialogUseBranch", &[&branch]), trf("mergeDialogResolveTheWholeFileWithThe", &[&branch]))
          } else {
            (trf("mergeDialogDeleteAsInBranch", &[&branch]), trf("mergeDialogResolveByDeletingTheFileAs", &[&branch]))
          };
          Button::new(SharedString::from(format!("merge-use-{side:?}-{name}"))).small().outline().label(label).tooltip(tip).disabled(busy).on_click(
            move |_, window, cx| {
              let _ = view.update(cx, |this, cx| this.run(Operation::Choose(choice.clone(), side), window, cx));
            },
          )
        })
      });
      let compare_branches = (branches.0.to_string(), branches.1.to_string());
      h_flex()
        .gap_2()
        .flex_wrap()
        .children(choose.into_iter().flatten())
        .child(
          Button::new(SharedString::from(format!("edit-merge-{name}")))
            .small()
            .primary()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .label(tr("mergeDialogResolveInEditor"))
            .disabled(busy)
            .on_click({
              let view = view.clone();
              move |_, _, cx| {
                // The workspace opens the file: an action dispatched from here would go to whatever has the focus once the dialog closes.
                let path = editor_path.clone();
                let _ = view.update(cx, |_, cx| cx.emit(MergeEvent::OpenFile(path)));
              }
            }),
        )
        .child(
          Button::new(SharedString::from(format!("merge-options-{name}")))
            .small()
            .ghost()
            .disabled(busy)
            .icon(IconName::Ellipsis)
            .accessibility_label(tr("mergeDialogMoreOptions"))
            .native_dropdown_menu(move |menu, _, _| {
              let (compare_root, compare_file) = (workspace.clone(), menu_path.clone());
              let (current, incoming) = compare_branches.clone();
              let open_root = workspace.clone();
              let reveal_root = workspace.clone();
              let open_file = menu_path.clone();
              let reveal_file = menu_path.clone();
              menu
                .item(PopupMenuItem::new(tr("mergeDialogCompareVersions")).on_click(move |_, window, cx| {
                  match MergeCompare::load(&compare_root, &compare_file, &current, &incoming) {
                    Ok(compare) => {
                      let view = cx.new(|_| compare);
                      let title = compare_file.clone();
                      window
                        .open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title.clone()).width(px(1000.)).p_5().child(view.clone()));
                    }
                    Err(error) => window.push_notification(crate::failure(error), cx),
                  }
                }))
                .item(PopupMenuItem::new(tr("mergeDialogOpenWithDefaultApp")).on_click(move |_, window, cx| {
                  if let Some(path) = ws_git::workdir_file(&open_root, Path::new(open_file.as_str())).filter(|path| path.exists()) {
                    cx.open_with_system(&path);
                  } else {
                    window.push_notification(crate::failure(tr("mergeDialogThisFileIsMissingFromThe")), cx);
                  }
                }))
                .item(PopupMenuItem::new(tr(crate::components::REVEAL_LABEL)).on_click(move |_, _, cx| {
                  if let Some(path) = ws_git::workdir_file(&reveal_root, Path::new(reveal_file.as_str())) {
                    cx.reveal_path(&path);
                  }
                }))
            }),
        )
    });
    v_flex()
      .id(SharedString::from(format!("merge-file-{name}")))
      .gap_2()
      .when(flat, |row| row.px_1().py_2())
      .when(!flat, |row| row.p_3().rounded_md().border_1().border_color(palette.border))
      .child(
        h_flex()
          .gap_3()
          .items_center()
          .child(status)
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(div().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(file_name))
              .children(directory.map(|directory| div().truncate().text_xs().text_color(muted).child(directory)))
              .children(note.clone().map(|(note, color)| div().text_xs().text_color(color).child(note))),
          )
          .when(resolve.is_none() && note.is_none(), |row| {
            row.child(Label::new(detail).text_xs().font_weight(FontWeight::MEDIUM).text_color(color).flex_none())
          })
          .children(resolve)
          .when(file.is_none() && !self.deleted.contains(path), |row| {
            let view = view.clone();
            row.child(
              Button::new(SharedString::from(format!("review-merge-{name}")))
                .small()
                .ghost()
                .icon(Icon::empty().path("icons/pencil.svg"))
                .label(tr("commonReview"))
                .tooltip(tr("mergeDialogOpenTheMergedFileInThe"))
                .disabled(busy)
                .on_click(move |_, _, cx| {
                  let path = review_path.clone();
                  let _ = view.update(cx, |_, cx| cx.emit(MergeEvent::OpenFile(path)));
                }),
            )
          })
          .when(file.is_none() && chosen.is_some(), |row| {
            row.child(
              Button::new(SharedString::from(format!("undo-merge-{name}")))
                .small()
                .ghost()
                .icon(Icon::empty().path("icons/undo-2.svg"))
                .label(tr("commonUndo"))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| this.run(Operation::Undo(undo_path.clone()), window, cx))),
            )
          })
          .when(file.is_none(), |row| {
            row.child(
              div()
                .size_5()
                .flex_none()
                .rounded_full()
                .bg(palette.new)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Check).size_3().text_color(palette.on_accent)),
            )
          }),
      )
      .children(actions)
  }
}

impl Render for MergeDialog {
  /// Show the current merge files and the resolution actions that remain available.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let remaining = self.state.files.len();
    let busy = self.task.is_some();
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // The files that still need a decision come first.
    let (open, done): (Vec<_>, Vec<_>) = self.paths.clone().into_iter().partition(|(path, _)| self.state.files.iter().any(|file| &file.path == path));
    let total = self.paths.len();
    let resolved = total.saturating_sub(remaining);
    let bulk: Vec<String> =
      self.state.files.iter().filter(|file| file.can_choose_side && file.ours && file.theirs).map(|file| file.path.clone()).collect();
    let bold = |text: SharedString| Label::new(text).font_weight(FontWeight::SEMIBOLD);
    v_flex()
      .gap_3()
      .pt_2()
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .justify_between()
          .child(
            h_flex()
              .gap_1()
              .items_center()
              .min_w_0()
              .child(Icon::empty().path("icons/git-merge.svg").size_4().text_color(muted))
              .child(Label::new(tr("mergeDialogMerging")).text_color(muted))
              .child(bold(self.source.clone()))
              .child(Label::new("into").text_color(muted))
              .child(bold(self.state.current_branch.clone().into())),
          )
          .child(
            h_flex()
              .gap_1()
              .child(
                Button::new("refresh-merge")
                  .ghost()
                  .small()
                  .icon(Icon::empty().path("icons/rotate-cw.svg"))
                  .label(tr("commonRefresh"))
                  .disabled(busy)
                  .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
              )
              .child(
                Button::new("close-merge").ghost().small().label(tr("commonClose")).disabled(busy).on_click(|_, window, cx| window.close_dialog(cx)),
              ),
          ),
      )
      .when(remaining == 0, |body| {
        body.child(
          h_flex()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(palette.diff_added)
            .child(Icon::new(IconName::Check).size_4().text_color(palette.new))
            .child(Label::new(tr("mergeDialogAllConflictedFilesHaveBeenResolved"))),
        )
      })
      .child(
        v_flex()
          .gap_2()
          .child(
            h_flex()
              .justify_between()
              .items_center()
              .child(Label::new(trf("mergeDialogResolvedOfTotalResolved", &[&resolved, &total])).font_weight(FontWeight::SEMIBOLD))
              .when(remaining > 0, |row| {
                row.child(
                  Label::new(trf("mergeDialogRemainingStillNeedSADecision", &[&remaining, &(if remaining == 1 { "s" } else { "" })]))
                    .text_sm()
                    .text_color(palette.conflicted),
                )
              }),
          )
          .child(
            div().h_1().w_full().rounded_full().bg(palette.border).child(div().h_full().rounded_full().bg(palette.new).w(relative(if total == 0 {
              1.
            } else {
              resolved as f32 / total as f32
            }))),
          ),
      )
      .when(bulk.len() > 1, |body| {
        let count = bulk.len();
        let buttons =
          [(MergeSide::Current, self.state.current_branch.clone()), (MergeSide::Incoming, self.source.to_string())].map(|(side, branch)| {
            let files = bulk.clone();
            Button::new(SharedString::from(format!("merge-all-{side:?}")))
              .small()
              .outline()
              .label(trf("mergeDialogUseBranchForAllCount", &[&branch, &count]))
              .tooltip(trf("mergeDialogResolveCountConflictedFilesWithThe", &[&count, &branch]))
              .disabled(busy)
              .on_click(cx.listener(move |this, _, window, cx| this.run(Operation::ChooseAll(files.clone(), side), window, cx)))
          });
        body.child(h_flex().gap_2().flex_wrap().children(buttons))
      })
      .child(
        v_flex()
          .id("merge-files")
          .max_h(rems(24.))
          .overflow_y_scrollbar()
          .gap_2()
          .when(!open.is_empty() && !done.is_empty(), |list| list.child(Label::new(tr("mergeDialogNeedsResolution")).text_xs().text_color(muted)))
          .children(open.iter().map(|(path, side)| self.file_row(path, *side, cx)))
          .when(!open.is_empty() && !done.is_empty(), |list| list.child(Label::new(tr("mergeDialogResolved")).text_xs().text_color(muted).pt_2()))
          .children(done.iter().map(|(path, side)| self.file_row(path, *side, cx))),
      )
      .child(
        h_flex()
          .flex_wrap()
          .text_sm()
          .text_color(muted)
          .child(
            div()
              .id("merge-command-line")
              .cursor_pointer()
              .text_color(palette.link)
              .hover(|link| link.text_color(palette.link_hover).underline())
              .child(tr("mergeDialogOpenInCommandLine"))
              .on_click(|_, window, cx| {
                window.close_dialog(cx);
                window.defer(cx, |window, cx| window.dispatch_action(Box::new(ToggleTerminal), cx));
              }),
          )
          .child(tr("mergeDialogYourToolOfChoiceOrClose")),
      )
      .child(
        h_flex()
          .gap_2()
          .justify_end()
          .items_center()
          .pt_3()
          .border_t_1()
          .border_color(palette.border)
          .when(remaining > 0, |row| {
            row.child(Label::new(trf("mergeDialogResolveRemainingMoreToContinue", &[&remaining])).text_sm().text_color(muted).flex_1())
          })
          .child(
            Button::new("abort-merge")
              .label(tr("mergeDialogAbortMerge"))
              .disabled(busy)
              .on_click(cx.listener(|this, _, window, cx| this.confirm_abort(window, cx))),
          )
          .child(
            Button::new("continue-merge")
              .primary()
              .label(tr("mergeDialogContinueMerge"))
              .loading(busy)
              .disabled(busy || remaining != 0)
              .on_click(cx.listener(|this, _, window, cx| this.run(Operation::Finish(false), window, cx))),
          ),
      )
  }
}
