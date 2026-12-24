//! The picture shown large over the window. Every place that opens a picture comes here, so they all look and close the same way.

use crate::strings::tr;
use crate::CloseImagePreview;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    Icon, IconName,
  },
  *,
};
use std::path::PathBuf;

use super::Workspace;

/// The share of the window's width and of its height that the picture may take.
const PICTURE_SHARE: f32 = 0.8;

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

  /// Puts the picture away and returns the keyboard to where it was.
  pub(super) fn close_image_preview(&mut self, _: &CloseImagePreview, window: &mut Window, cx: &mut Context<Self>) {
    let Some(shown) = self.image_preview.take() else { return };
    let back = shown.previous.unwrap_or_else(|| self.focus_handle.clone());
    window.focus(&back, cx);
    cx.notify();
  }

  /// The picture in the middle of the dimmed window; Escape, a click anywhere or the cross puts it away.
  pub(super) fn render_image_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let shown = self.image_preview.as_ref()?;
    let close = cx.listener(|this, _: &ClickEvent, window, cx| this.close_image_preview(&CloseImagePreview, window, cx));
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
          .child(div().relative().w(relative(PICTURE_SHARE)).h(relative(PICTURE_SHARE)).child(
            img(shown.path.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).id("image-preview-picture").test_support(),
          ))
          .child(
            div().absolute().top_4().right_4().child(
              Button::new("image-preview-close")
                .ghost()
                .rounded_md()
                .size_9()
                .icon(Icon::new(IconName::Close).text_color(gpui_kit::white()))
                .tooltip(tr("Close (Esc)"))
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
