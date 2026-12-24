//! Patch export and import with a preview, and the link to the selected lines on the hosting service.

use super::*;
use crate::strings::{tr, trf};
use crate::theme::FONT_SIZE_SM;
use ws_git::PatchFile;

/// The files of a patch above its text, which is built only where it is in view.
fn patch_view(files: &[PatchFile], lines: Rc<Vec<SharedString>>, mono: SharedString, muted: Hsla) -> Div {
  let rows = files.iter().map(|file| {
    let counts = if file.binary { "binary".to_owned() } else { format!("+{} −{}", file.added, file.removed) };
    h_flex().gap_2().child(Label::new(file.path.clone())).child(Label::new(counts).text_size(FONT_SIZE_SM).text_color(muted))
  });
  let list =
    uniform_list("patch-lines", lines.len(), move |range, _, _| range.map(|line| div().whitespace_nowrap().child(lines[line].clone())).collect());
  v_flex()
    .gap_3()
    .child(v_flex().id("patch-files").max_h_32().overflow_y_scroll().children(rows))
    .child(div().h_80().font_family(mono).text_size(FONT_SIZE_SM).child(list.size_full()))
}

/// The lines of a patch, ready to draw.
fn patch_lines(text: &str) -> Rc<Vec<SharedString>> {
  Rc::new(text.lines().map(|line| line.to_owned().into()).collect())
}

impl Workspace {
  /// Preview the changes of tracked files as a patch and save it where the user says.
  pub(super) fn export_changes_patch(&mut self, _: &crate::ExportPatch, window: &mut Window, cx: &mut Context<Self>) {
    self.export_patch("changes.patch", ws_git::changes_patch, window, cx);
  }

  /// Preview a patch read off the interface thread, with the button that saves it.
  pub(super) fn export_patch(
    &mut self,
    name: &'static str,
    read: impl FnOnce(&Path) -> Result<Vec<u8>, String> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("commonOpenGitProject")), cx);
      return;
    };
    let folder = root.clone();
    let work = cx.background_executor().spawn(async move {
      let patch = read(&root)?;
      let files = ws_git::patch_files(&patch)?;
      Ok::<_, String>((patch, files))
    });
    cx.spawn_in(window, async move |_, cx| {
      let result = work.await;
      let _ = cx.update(|window, cx| match result {
        Err(error) => window.push_notification(crate::failure(error), cx),
        Ok((patch, files)) => {
          let lines = patch_lines(&String::from_utf8_lossy(&patch));
          let patch = Rc::new(patch);
          window.open_dialog(cx, move |dialog, _, cx| {
            let (patch, folder) = (patch.clone(), folder.clone());
            let view = patch_view(&files, lines.clone(), cx.theme().mono_font_family.clone(), cx.theme().muted_foreground);
            dialog.centered_modal().title(tr("patchesExportPatch")).width(crate::components::MODAL_WIDE).p_5().child(
              v_flex().gap_3().child(view).child(h_flex().justify_end().child(
                Button::new("save-patch").primary().label(tr("commonSaveEllipsis")).on_click(move |_, window, cx| {
                  window.close_dialog(cx);
                  let selected = cx.prompt_for_new_path(&folder, Some(name));
                  let patch = patch.clone().to_vec();
                  window
                    .spawn(cx, async move |cx| {
                      let Ok(Ok(Some(destination))) = selected.await else { return };
                      let written = cx.background_spawn(async move { std::fs::write(destination, patch) }).await;
                      let _ = cx.update(|window, cx| match written {
                        Ok(()) => window.push_notification(Notification::success(tr("patchesPatchSaved")), cx),
                        Err(error) => window.push_notification(crate::failure(trf("patchesWritePatchFailed", &[&error])), cx),
                      });
                    })
                    .detach();
                }),
              )),
            )
          });
        }
      });
    })
    .detach();
  }

  /// Pick a patch file, show what it would change and whether it fits, and apply it only on the button.
  pub(super) fn import_patch(&mut self, _: &crate::ApplyPatch, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("commonOpenGitProject")), cx);
      return;
    };
    let picked =
      cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr("commonPreview").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(file) = paths.into_iter().next() else { return };
      let preview = cx
        .background_spawn({
          let (root, file) = (root.clone(), file.clone());
          async move { ws_git::preview_patch(&root, &file) }
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| match preview {
        Ok(preview) => this.show_patch_preview(root, file, preview, window, cx),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// The preview of an import, with Apply when the patch fits.
  fn show_patch_preview(&mut self, root: PathBuf, file: PathBuf, preview: ws_git::PatchPreview, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity().downgrade();
    let lines = patch_lines(&preview.text);
    let preview = Rc::new(preview);
    window.open_dialog(cx, move |dialog, _, cx| {
      let (workspace, root, file, checked) = (workspace.clone(), root.clone(), file.clone(), preview.clone());
      let view = patch_view(&preview.files, lines.clone(), cx.theme().mono_font_family.clone(), cx.theme().muted_foreground);
      let danger = cx.theme().danger;
      dialog.centered_modal().title(tr("patchesApplyPatch")).width(crate::components::MODAL_WIDE).p_5().child(
        v_flex().gap_3().child(view).children(preview.problem.clone().map(|problem| Label::new(problem).text_color(danger))).child(
          h_flex().justify_end().child(
            Button::new("apply-patch").primary().label(tr("patchesApplyWorking")).disabled(preview.problem.is_some()).on_click(
              move |_, window, cx| {
                window.close_dialog(cx);
                // A large patch rewrites many files, so it is applied off the interface thread.
                let work = cx.background_executor().spawn({
                  let (root, file, text) = (root.clone(), file.clone(), checked.text.clone());
                  async move { ws_git::apply_patch(&root, &file, &text) }
                });
                let workspace = workspace.clone();
                window
                  .spawn(cx, async move |cx| {
                    let result = work.await;
                    let _ = workspace.update_in(cx, |this, window, cx| {
                      match result {
                        Ok(()) => window.push_notification(Notification::success(tr("patchesPatchApplied")), cx),
                        Err(error) => window.push_notification(crate::failure(error), cx),
                      }
                      this.refresh_after_change(cx);
                    });
                  })
                  .detach();
              },
            ),
          ),
        ),
      )
    });
  }

  /// Copy the address of the selected lines, at the checked-out commit, on the service that hosts the repository.
  pub(super) fn copy_permalink(&mut self, _: &crate::CopyPermalink, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    let Some((path, first, last, buffer)) = editor.read(cx).selected_lines(cx) else {
      window.push_notification(Notification::info(tr("patchesOpenTextFile")), cx);
      return;
    };
    let Some(web) = self.web_repository(cx) else {
      window.push_notification(crate::failure(tr("commonProjectNoRemote")), cx);
      return;
    };
    // The line numbers come from the live buffer, so the link is checked against the buffer and not only against the file on disk.
    // Reading the commit and the file's state can take long, so both happen off the interface thread.
    let work = cx
      .background_executor()
      .spawn(async move { ws_git::permalink_source_for_selection(&path, ws_git::Selection { text: &buffer, first, last }) });
    cx.spawn_in(window, async move |_, cx| {
      let source = work.await;
      let _ = cx.update(|window, cx| match source {
        Ok(source) => {
          cx.write_to_clipboard(ClipboardItem::new_string(ws_hosting::permalink(&web, &source.commit, &source.file, first, last)));
          match source.warning {
            Some(warning) => window.push_notification(Notification::warning(trf("patchesLinkCopiedWarning", &[&warning])), cx),
            None => window.push_notification(Notification::success(tr("reviewCopiedLink")), cx),
          }
        }
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }
}

impl crate::editor::EditorPanel {
  /// The file in front, the first and last line, counted from 1, that the selection covers, and the text of the buffer they belong to.
  pub(crate) fn selected_lines(&self, cx: &App) -> Option<(PathBuf, u32, u32, String)> {
    let path = self.active_file().filter(|path| self.contains_buffer(path))?.to_path_buf();
    let state = self.buffer_state(&path)?;
    let state = state.read(cx);
    let text = state.text().to_string();
    let selection = state.selected_range();
    let line = |offset: usize| text.as_bytes()[..offset.min(text.len())].iter().filter(|byte| **byte == b'\n').count() as u32 + 1;
    // A selection that ends at the start of a line does not include that line.
    let end = if selection.end > selection.start && text[..selection.end].ends_with('\n') { selection.end - 1 } else { selection.end };
    Some((path, line(selection.start), line(end), text))
  }
}
