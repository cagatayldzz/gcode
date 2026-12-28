//! The picture shown large in a dialog. Every place that opens a picture comes here, so they all look and close the same way.

use crate::image_menu::{with_image_menu, ImageCommand, RunImageCommand};
use crate::strings::{tr, trf};
use crate::CloseImagePreview;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::path::PathBuf;

use super::Workspace;

/// The share of the window's width and of its height that a large picture or video may take.
pub(super) const PREVIEW_SHARE: f32 = 0.8;

// Opening, closing and drawing of the large picture.
impl Workspace {
  /// Shows the picture at `path` in a dialog, which closes on Escape, its cross or a click beside it and gives the keyboard back.
  pub(super) fn show_image(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.weak_entity();
    let chosen = path.clone();
    let run: RunImageCommand = std::rc::Rc::new(move |command, window, cx| {
      // The dialog would cover the tab or the message box that is asked for.
      if matches!(command, ImageCommand::OpenTab | ImageCommand::AddToChat) {
        window.close_dialog(cx);
      }
      let _ = workspace.update(cx, |this, cx| this.run_image_command(command, chosen.clone(), window, cx));
    });
    window.open_dialog(cx, move |dialog, window, cx| {
      // Measured anew on every frame, so the picture follows the size of the window.
      let view = window.viewport_size();
      let download = run.clone();
      // The box takes what the dialog leaves; the picture fits inside it without being cut. It is taken out of the flow: in it,
      // `img` sizes its height from its own proportions and runs past the window.
      let picture = div()
        .id("image-preview-box")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(img(path.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).id("image-preview-picture").test_support());
      dialog.w(view.width * PREVIEW_SHARE).margin_top(view.height * (1. - PREVIEW_SHARE) / 2.).child(
        v_flex()
          .id("image-preview")
          .test_support()
          .h(view.height * PREVIEW_SHARE)
          .gap_2()
          .child(
            h_flex().child(
              Button::new("image-preview-download")
                .ghost()
                .small()
                .icon(Icon::empty().path("icons/download.svg"))
                .tooltip(tr("commonDownloadACopy"))
                .on_click(move |_, window, cx| download(ImageCommand::Download, window, cx)),
            ),
          )
          .child(with_image_menu(picture, true, run.clone(), cx)),
      )
    });
  }

  /// Puts the video away and returns the keyboard to where it was.
  pub(super) fn close_image_preview(&mut self, _: &CloseImagePreview, window: &mut Window, cx: &mut Context<Self>) {
    self.close_video(window, cx);
  }

  /// Carries out what was chosen for the picture at `path`, from the large view or from a place that shows it small.
  pub(super) fn run_image_command(&mut self, command: ImageCommand, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    // The file may have been removed since it was drawn.
    if !path.is_file() {
      window.push_notification(crate::failure(trf("commonNotAnyMore", &[&path.display()])), cx);
      return;
    }
    match command {
      ImageCommand::Copy => Self::copy_image(path, window, cx),
      ImageCommand::Download => Self::download_copy(path, "imagePreviewSavePictureFailed", window, cx),
      ImageCommand::OpenTab => {
        match self.shown_chat.clone() {
          Some(chat) => {
            let project = chat.read(cx).conversation.project.clone();
            self.enter_chat_project(project, window, cx);
          }
          None => self.show_code(window, cx),
        }
        self.open_file(path, window, cx);
      }
      ImageCommand::AddToChat => self.attach_to_message(path, None, window, cx),
    }
  }

  /// Puts the picture on the clipboard. The file is read in the background, so that a big one does not stop the window.
  fn copy_image(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let format = path.extension().and_then(|extension| match extension.to_string_lossy().to_ascii_lowercase().as_str() {
      "png" => Some(ImageFormat::Png),
      "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
      "gif" => Some(ImageFormat::Gif),
      "webp" => Some(ImageFormat::Webp),
      "bmp" => Some(ImageFormat::Bmp),
      "tif" | "tiff" => Some(ImageFormat::Tiff),
      "svg" => Some(ImageFormat::Svg),
      "ico" => Some(ImageFormat::Ico),
      _ => None,
    });
    let Some(format) = format else {
      window.push_notification(crate::failure(tr("imagePreviewKindPictureFailed")), cx);
      return;
    };
    let read = cx.background_executor().spawn(async move { std::fs::read(path) });
    cx.spawn_in(window, async move |this, cx| {
      let read = read.await;
      let _ = this.update_in(cx, |_, window, cx| match read {
        Ok(bytes) => cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(format, bytes))),
        Err(error) => window.push_notification(crate::failure(trf("imagePreviewCopyPictureFailed", &[&error])), cx),
      });
    })
    .detach();
  }

  /// Asks where to save a copy of a picture or a video, starting in the downloads folder, and writes it there. `failed` is the key
  /// of the text that says it could not be written.
  pub(super) fn download_copy(path: PathBuf, failed: &'static str, window: &mut Window, cx: &mut Context<Self>) {
    let folder = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads")).unwrap_or_else(std::env::temp_dir);
    let chosen = cx.prompt_for_new_path(&folder, Some(&crate::attachment_view::display_name(&path)));
    cx.spawn_in(window, async move |this, cx| {
      // A dismissed dialog asks for nothing.
      let Ok(Ok(Some(target))) = chosen.await else { return };
      // Copying a file onto itself would empty it.
      if target == path {
        return;
      }
      let copied = cx.background_executor().spawn(async move { std::fs::copy(path, target) }).await;
      if let Err(error) = copied {
        let _ = this.update_in(cx, |_, window, cx| {
          window.push_notification(crate::failure(trf(failed, &[&error])), cx);
        });
      }
    })
    .detach();
  }
}
