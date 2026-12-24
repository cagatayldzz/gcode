//! Confirm and run explicit history rewrites for the project that opened the menu.

use super::*;
use crate::strings::{tr, trf};
use ws_git::{HistoryHead, Operation, ResetMode};

/// Captures the repository and rewrite chosen from a Git menu.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
pub(super) struct RewriteHistory {
  pub root: PathBuf,
  pub rewrite: Rewrite,
}

/// Opens a commit sequence editor for the selected history range.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
pub(super) struct EditCommitSequence {
  pub root: PathBuf,
  pub selected: String,
}

/// Stores the details of a history rewrite until confirmation and execution.
#[derive(Clone, PartialEq)]
pub(super) enum Rewrite {
  Reset { id: String, mode: ResetMode },
  Rebase { branch: String, remote: Option<String> },
  Sequence { sequence: ws_git::CommitSequence, rows: Vec<(String, bool)> },
}

impl Rewrite {
  /// Describe the effect of the selected rewrite for the current HEAD.
  fn confirmation(&self, head: &HistoryHead) -> (String, &'static str, &'static str) {
    let label = head.label();
    match self {
      Self::Reset { id, mode } => {
        let short: String = id.chars().take(7).collect();
        let description = match mode {
          ResetMode::Soft => {
            tr("Move HEAD and keep the staging area and working files. Commits removed from the branch may already have been published.")
          }
          ResetMode::Mixed => tr("Move HEAD and reset the staging area to this commit. Keep working files and leave their changes unstaged."),
          ResetMode::Hard => {
            tr("Move HEAD and discard staged and unstaged tracked changes. Untracked or ignored files in the way of checkout may also be deleted.")
          }
        };
        (trf("Reset {label} to {short}?", &[&label, &short]), description, tr("Reset"))
      }
      Self::Rebase { branch, remote } => {
        let base = remote.as_ref().map_or_else(|| branch.clone(), |remote| format!("{remote}/{branch}"));
        (
          trf("Rebase {label} onto {base}?", &[&label, &base]),
          tr("Replay the current branch's commits on the selected branch. This can rewrite commit IDs that may already have been published."),
          tr("Rebase"),
        )
      }
      Self::Sequence { .. } => (
        trf("Rewrite commits on {label}?", &[&label]),
        tr("Replay the chosen commit order and combine marked commits with their predecessors."),
        tr("Rewrite History"),
      ),
    }
  }
}

impl Workspace {
  /// Check the project, pending Git work, and unsaved buffers before a rewrite can proceed.
  fn git_rewrite_available(&self, root: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let error = if self.projects.active.as_deref() != Some(root) {
      tr("The active project changed. Open the operation again.")
    } else if self.merge_task.is_some()
      || self.remote_work.is_some()
      || self.committing
      || self.discarding
      || self.stage_task.is_some()
      || self.stash_task.is_some()
      || self.switching_branch.is_some()
      || self.git.as_ref().is_none_or(|git| git.operation != Operation::Idle)
    {
      tr("Finish the current Git operation before rewriting history.")
    } else if self.has_pending_editor_changes(root, cx)
      || ws_git::workdir_file(root, Path::new("")).is_some_and(|workdir| self.has_pending_editor_changes(&workdir, cx))
    {
      tr("Save the affected editor files before rewriting history.")
    } else {
      return true;
    };
    window.push_notification(crate::failure(error), cx);
    false
  }

  /// Check for dirty buffers or in-flight saves within the repository's tree.
  pub(super) fn has_pending_editor_changes(&self, root: &Path, cx: &App) -> bool {
    self.editor_panels().any(|panel| panel.read(cx).has_unsaved_under(root)) || self.editor_saves.keys().any(|path| path.starts_with(root))
  }

  /// Capture the expected HEAD before asking the user to confirm the change.
  pub(super) fn confirm_history_rewrite(&mut self, action: &RewriteHistory, window: &mut Window, cx: &mut Context<Self>) {
    if !self.git_rewrite_available(&action.root, window, cx) {
      return;
    }
    self.branch_menu_open = false;
    let action = action.clone();
    let head = match ws_git::history_head(&action.root) {
      Ok(head) => head,
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    };
    let (title, description, button) = action.rewrite.confirmation(&head);
    let title: SharedString = title.into();
    let workspace = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, action, head) = (workspace.clone(), action.clone(), head.clone());
      alert.centered_modal().title(title.clone()).description(description).confirm().ok_text(button).ok_variant(ButtonVariant::Danger).on_ok(
        move |_, window, cx| {
          let _ = workspace.update(cx, |this, cx| this.rewrite_history(action.clone(), head.clone(), window, cx));
          true
        },
      )
    });
    cx.notify();
  }

  /// Recheck the workspace and dispatch the confirmed rewrite to the background Git worker.
  fn rewrite_history(&mut self, action: RewriteHistory, expected: HistoryHead, window: &mut Window, cx: &mut Context<Self>) {
    let RewriteHistory { root, rewrite } = action;
    if !self.git_rewrite_available(&root, window, cx) {
      return;
    }
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        match rewrite {
          Rewrite::Sequence { sequence, rows } => ws_git::rewrite_commit_sequence(&root, &sequence, &rows).map(|state| {
            if state == Operation::Rebase {
              tr("History rewrite paused. Resolve and stage the conflicts, then continue, skip, or abort.")
            } else {
              tr("History rewritten.")
            }
          }),
          Rewrite::Reset { id, mode } => ws_git::reset_to_commit(&root, &expected, &id, mode).map(|()| tr("Reset complete.")),
          Rewrite::Rebase { branch, remote } => ws_git::rebase_onto(&root, &expected, &branch, remote.as_deref()).map(|state| {
            if state == Operation::Rebase {
              tr("Rebase paused. Resolve and stage the conflicts, then continue, skip, or abort.")
            } else {
              tr("Rebase complete.")
            }
          }),
        }
      }
    });
    self.merge_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.merge_task = None;
        if this.settle_job(&root, cx) {
          this.load_history(cx);
        }
        match result {
          Ok(message) => window.push_notification(Notification::info(this.say_where(&root, message.into())), cx),
          Err(error) => window.push_notification(crate::failure(this.say_where(&root, error)), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }
}

/// Identifies a dragged commit without depending on its current position.
#[derive(Clone)]
struct DragCommit(String);

/// Displays the commit subject while its row is being dragged.
struct CommitDragLabel(SharedString);

impl Render for CommitDragLabel {
  /// Keep the drag preview readable over the history modal.
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div().px_2().py_1().rounded_md().bg(cx.theme().muted).child(Label::new(self.0.clone()))
  }
}

/// Owns the editable oldest-first order until the user applies it.
struct SequenceEditor {
  workspace: WeakEntity<Workspace>,
  root: PathBuf,
  original: ws_git::CommitSequence,
  rows: Vec<(ws_git::RewriteCommit, bool)>,
}

impl SequenceEditor {
  /// Move a commit to the target slot and keep the first entry as a standalone commit.
  fn move_to(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
    if from == to {
      return;
    }
    let row = self.rows.remove(from);
    self.rows.insert(to, row);
    self.rows[0].1 = false;
    cx.notify();
  }
}

impl Render for SequenceEditor {
  /// Preview the order and designate which commits to combine with their predecessor.
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme();
    let changed = self.rows.iter().zip(&self.original.commits).any(|((commit, squash), original)| commit.id != original.id || *squash);
    let rows = self.rows.iter().enumerate().map(|(index, (commit, squash))| {
      let id = commit.id.to_string();
      let subject = SharedString::from(commit.summary.clone());
      let last = index + 1 == self.rows.len();
      let muted = theme.muted;
      let target = id.clone();
      h_flex()
        .id(SharedString::from(format!("commit-sequence-{id}")))
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .drag_over::<DragCommit>(move |row, _, _, _| row.bg(muted))
        .on_drag(DragCommit(id.clone()), {
          let subject = subject.clone();
          move |_, _, _, cx| cx.new(|_| CommitDragLabel(subject.clone()))
        })
        .on_drop(cx.listener(move |this, dragged: &DragCommit, _, cx| {
          let from = this.rows.iter().position(|(commit, _)| commit.id.to_string() == dragged.0);
          let to = this.rows.iter().position(|(commit, _)| commit.id.to_string() == target);
          if let Some((from, to)) = from.zip(to) {
            this.move_to(from, to, cx);
          }
        }))
        .child(Icon::empty().path("icons/grip-vertical.svg").size_4().text_color(theme.muted_foreground))
        .child(Label::new(id[..7].to_owned()).text_color(theme.muted_foreground))
        .child(div().flex_1().min_w_0().truncate().child(subject))
        .child(
          Button::new(SharedString::from(format!("commit-up-{id}")))
            .small()
            .ghost()
            .label(tr("Up"))
            .disabled(index == 0)
            .on_click(cx.listener(move |this, _, _, cx| this.move_to(index, index.saturating_sub(1), cx))),
        )
        .child(
          Button::new(SharedString::from(format!("commit-down-{id}")))
            .small()
            .ghost()
            .label(tr("Down"))
            .disabled(last)
            .on_click(cx.listener(move |this, _, _, cx| this.move_to(index, index + 1, cx))),
        )
        .child(Checkbox::new(SharedString::from(format!("commit-squash-{id}"))).label(tr("Squash")).checked(*squash).disabled(index == 0).on_click(
          cx.listener(move |this, checked, _, cx| {
            this.rows[index].1 = *checked;
            cx.notify();
          }),
        ))
    });
    v_flex()
      .gap_3()
      .child(Label::new(trf("{} · oldest first", &[&self.original.head.label()])))
      .child(Label::new(tr("Drag commits to reorder them. Squash combines a commit and its message with the commit above it.")))
      .child(v_flex().max_h_80().children(rows).overflow_y_scrollbar())
      .child(Label::new(tr("Applying this plan rewrites commit IDs, including any commits already published.")).text_color(theme.muted_foreground))
      .child(Button::new("apply-commit-sequence").danger().label(tr("Rewrite History")).disabled(!changed).on_click(cx.listener(
        |this, _, window, cx| {
          let sequence = this.original.clone();
          let expected = sequence.head.clone();
          let rows = this.rows.iter().map(|(commit, squash)| (commit.id.to_string(), *squash)).collect();
          let root = this.root.clone();
          window.close_dialog(cx);
          let _ = this.workspace.update(cx, |workspace, cx| {
            workspace.rewrite_history(RewriteHistory { root, rewrite: Rewrite::Sequence { sequence, rows } }, expected, window, cx);
          });
        },
      )))
  }
}

impl Workspace {
  /// Prepare the editable commit range off the UI thread and open it for the same project.
  pub(super) fn open_commit_sequence(&mut self, action: &EditCommitSequence, window: &mut Window, cx: &mut Context<Self>) {
    if !self.git_rewrite_available(&action.root, window, cx) {
      return;
    }
    let EditCommitSequence { root, selected } = action.clone();
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::commit_sequence(&root, &selected) }
    });
    self.merge_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.merge_task = None;
        cx.notify();
        if this.projects.active.as_deref() != Some(root.as_path()) {
          return;
        }
        match result {
          Ok(original) if original.commits.len() > 1 => {
            let rows = original.commits.iter().cloned().map(|commit| (commit, false)).collect();
            let workspace = cx.entity().downgrade();
            let editor = cx.new(|_| SequenceEditor { workspace, root, original, rows });
            window.open_dialog(cx, move |dialog, _, _| {
              dialog.centered_modal().title(tr("Reorder or Squash Commits")).width(crate::components::MODAL_WIDE).p_4().child(editor.clone())
            });
          }
          Ok(_) => window.push_notification(Notification::info(tr("Choose an older commit to include at least two commits.")), cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    }));
    cx.notify();
  }
}
