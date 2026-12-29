//! Writing a previewed rename. A rename that half-applies leaves a project that does not build, so it is all or nothing: the files
//! it touches are locked, the closed ones are checked and written in the background, and the open buffers change only after that.

use super::*;
use crate::editor::RenamePlan;
use crate::strings::{tr, trf};
use std::sync::Arc;

// Applying a rename.
impl Workspace {
  /// The first open buffer of the plan that no longer has the text the preview was made from, or that was open and is not any more.
  fn stale_buffer(&self, plan: &RenamePlan, open: &[usize], cx: &App) -> Option<PathBuf> {
    open.iter().map(|&index| &plan.previews[index]).find_map(|preview| {
      let held = self.editor_for_path(&preview.path, cx).read(cx).buffer_holds(&preview.path, &preview.before, cx);
      (held != Some(true)).then(|| preview.path.clone())
    })
  }

  /// Applies `plan` after the user confirmed it. Nothing is written if a file changed since the preview.
  pub(super) fn apply_rename(&mut self, plan: Arc<RenamePlan>, window: &mut Window, cx: &mut Context<Self>) {
    // Another operation that writes files, or a save of one of these, must finish first.
    if self.replacement_task.is_some()
      || self.file_mutation_pending()
      || plan.previews.iter().any(|preview| self.editor_saves.contains_key(&preview.path))
    {
      window.push_notification(crate::failure(tr("fileActionsWaitCurrent")), cx);
      return;
    }
    let (mut open, mut closed) = (Vec::new(), Vec::new());
    for (index, preview) in plan.previews.iter().enumerate() {
      if self.editor_for_path(&preview.path, cx).read(cx).contains_buffer(&preview.path) {
        open.push(index);
      } else {
        closed.push(preview.clone());
      }
    }
    if let Some(path) = self.stale_buffer(&plan, &open, cx) {
      window.push_notification(crate::failure(trf("renameChangedAfter", &[&path.display()])), cx);
      return;
    }
    // Locked files are read-only in the editor and cannot be saved, so the buffers stay as checked while the disk is written.
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.lock_replacement_files(plan.previews.iter().map(|preview| preview.path.clone()), cx));
    }
    let closed = Arc::new(closed);
    let work = cx.background_executor().spawn({
      let closed = closed.clone();
      async move { ws_language::write_unchanged(&closed) }
    });
    self.replacement_task = Some(cx.spawn_in(window, async move |this, cx| {
      let written = work.await;
      let Ok(stale) = this.update_in(cx, |this, _, cx| written.map(|()| this.stale_buffer(&plan, &open, cx))) else { return };
      // A buffer can still change under the lock, for one when another program writes its file: undo what was written.
      let result = match stale {
        Ok(Some(path)) => {
          let changed = trf("renameChangedAfter", &[&path.display()]);
          let restored = cx.background_executor().spawn(async move { ws_language::restore_written(&closed) }).await;
          Err(match restored {
            Ok(()) => changed,
            Err(error) => format!("{changed} {error}"),
          })
        }
        other => other.map(drop),
      };
      let _ = this.update_in(cx, |this, window, cx| {
        this.replacement_task = None;
        for panel in this.editor_panels() {
          panel.update(cx, |editor, cx| editor.lock_replacement_files([], cx));
        }
        match result {
          Ok(()) => {
            for preview in open.iter().map(|&index| &plan.previews[index]) {
              this.editor_for_path(&preview.path, cx).update(cx, |editor, cx| editor.install_rename(preview, window, cx));
            }
            window.push_notification(Notification::success(tr("gitToolsSymbolRenamed")), cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }
}
