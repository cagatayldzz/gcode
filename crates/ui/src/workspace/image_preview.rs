//! The picture shown large over the window. Every place that opens a picture comes here, so they all look and close the same way.

use crate::image_menu::{with_image_menu, ImageCommand, RunImageCommand};
use crate::strings::{tr, trf};
use crate::CloseImagePreview;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex, Icon, IconName, WindowExt as _,
  },
  *,
};
use std::path::PathBuf;

use super::Workspace;

/// The share of the window's width and of its height that a large picture or video may take.
pub(super) const PREVIEW_SHARE: f32 = 0.8;

/// The picture on screen and what the keyboard was on before it.
pub(super) struct ImagePreview {
  /// The file shown.
  path: PathBuf,
  /// Holds the keyboard while the picture is up, so that Escape reaches it and not what is under it.
  focus: FocusHandle,
  /// Gets the keyboard back when the picture is put away.
  previous: Option<FocusHandle>,
}

// Opening, closing and drawing of the large picture.
impl Workspace {
  /// Shows the picture at `path` over the whole window and gives it the keyboard.
  pub(super) fn show_image(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    // A second picture opened over the first keeps the place to go back to.
    let (focus, previous) = match self.image_preview.take() {
      Some(shown) => (shown.focus, shown.previous),
      None => (cx.focus_handle(), window.focused(cx)),
    };
    window.focus(&focus, cx);
    self.image_preview = Some(ImagePreview { path, focus, previous });
    cx.notify();
  }

  /// Puts the picture, or the video, away and returns the keyboard to where it was.
  pub(super) fn close_image_preview(&mut self, _: &CloseImagePreview, window: &mut Window, cx: &mut Context<Self>) {
    // A video is put away by the same command.
    self.close_video(window, cx);
    let Some(shown) = self.image_preview.take() else { return };
    let back = shown.previous.unwrap_or_else(|| self.focus_handle.clone());
    window.focus(&back, cx);
    cx.notify();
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
        // The large view would cover the tab that is asked for.
        self.close_image_preview(&CloseImagePreview, window, cx);
        match self.shown_chat.clone() {
          Some(chat) => {
            let project = chat.read(cx).conversation.project.clone();
            self.enter_chat_project(project, window, cx);
          }
          None => self.show_code(window, cx),
        }
        self.open_file(path, window, cx);
      }
      ImageCommand::AddToChat => {
        // The message box must be seen to take the picture.
        self.close_image_preview(&CloseImagePreview, window, cx);
        self.attach_to_message(path, None, window, cx);
      }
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

  /// The picture in the middle of the dimmed window; Escape, a click anywhere or the cross puts it away.
  pub(super) fn render_image_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let shown = self.image_preview.as_ref()?;
    let close = cx.listener(|this, _: &ClickEvent, window, cx| this.close_image_preview(&CloseImagePreview, window, cx));
    let path = shown.path.clone();
    let workspace = cx.weak_entity();
    let run: RunImageCommand = std::rc::Rc::new(move |command, window, cx| {
      let _ = workspace.update(cx, |this, cx| this.run_image_command(command, path.clone(), window, cx));
    });
    let picture = div()
      .id("image-preview-box")
      .relative()
      .w(relative(PREVIEW_SHARE))
      .h(relative(PREVIEW_SHARE))
      .child(img(shown.path.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).id("image-preview-picture").test_support());
    Some(
      deferred(
        div()
          .id("image-preview")
          .test_support()
          .key_context("ImagePreview")
          .track_focus(&shown.focus)
          .absolute()
          .inset_0()
          .occlude()
          .flex()
          .items_center()
          .justify_center()
          .bg(gpui_kit::black().opacity(0.8))
          .cursor_pointer()
          // The box has the same share of every window; the picture fits inside it without being cut.
          // The picture is taken out of the flow: in it, `img` sizes its height from its own proportions and runs past the window.
          .child(with_image_menu(picture, true, run.clone(), cx))
          .child(
            h_flex()
              .absolute()
              .top_4()
              .right_4()
              .gap_2()
              .child(
                Button::new("image-preview-download")
                  .ghost()
                  .rounded_md()
                  .size_9()
                  .icon(Icon::empty().path("icons/download.svg").text_color(gpui_kit::white()))
                  .tooltip(tr("commonDownloadACopy"))
                  .on_click(move |_, window, cx| {
                    // The click must not also reach the backdrop, which closes.
                    cx.stop_propagation();
                    run(ImageCommand::Download, window, cx);
                  }),
              )
              .child(
                Button::new("image-preview-close")
                  .ghost()
                  .rounded_md()
                  .size_9()
                  .icon(Icon::new(IconName::Close).text_color(gpui_kit::white()))
                  .tooltip(tr("commonCloseEsc"))
                  .on_click(cx.listener(|this, _, window, cx| {
                    // The click must not also reach the backdrop, which closes too.
                    cx.stop_propagation();
                    this.close_image_preview(&CloseImagePreview, window, cx);
                  })),
              ),
          )
          .on_click(close),
      )
      .with_priority(4)
      .into_any_element(),
    )
  }
}
