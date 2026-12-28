//! A video played over the whole window, where a picture would be shown large.

#[cfg(target_os = "macos")]
use crate::strings::{tr, trf};
#[cfg(target_os = "macos")]
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::path::PathBuf;

use super::Workspace;

/// The player on screen and what belongs to it while it is up.
#[cfg(target_os = "macos")]
pub(super) struct VideoPreview {
  /// The file played.
  path: PathBuf,
  /// The web view that plays it, shared with the drawing that places it.
  view: std::rc::Rc<crate::video_player::View>,
  /// Holds the keyboard of the window while the player is up, so that its keys do not reach what is under it.
  focus: FocusHandle,
  /// Gets the keyboard back when the player is put away.
  previous: Option<FocusHandle>,
  /// Whether the player made the window full screen, which is then undone with it.
  entered_fullscreen: bool,
  /// Carries out what the player asks for; it ends with the player.
  _messages: Task<()>,
}

/// Without a web view there is no player.
#[cfg(not(target_os = "macos"))]
pub(super) enum VideoPreview {}

// Opening, closing and drawing of the player.
impl Workspace {
  /// Plays the video at `path` over the whole window.
  #[cfg(target_os = "macos")]
  pub(super) fn show_video(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    use futures::StreamExt as _;
    if !path.is_file() {
      window.push_notification(crate::failure(trf("commonNotAnyMore", &[&path.display()])), cx);
      return;
    }
    self.close_video(window, cx);
    let labels = serde_json::json!({
      "name": crate::attachment_view::display_name(&path),
      "play": tr("videoPlayerPlayPause"),
      "back": tr("videoPlayerBack"),
      "forward": tr("videoPlayerForward"),
      "mute": tr("videoPlayerMute"),
      "volume": tr("videoPlayerVolume"),
      "seek": tr("videoPlayerSeek"),
      "speed": tr("videoPlayerSpeed"),
      "repeat": tr("videoPlayerRepeat"),
      "fullscreen": tr("videoPlayerFullScreen"),
      "download": tr("commonDownloadACopy"),
      "close": tr("commonCloseEsc"),
      "failed": tr("videoPlayerCannotPlay"),
      "external": tr("videoPlayerOpenExternally"),
    });
    let previous = window.focused(cx);
    let (sender, mut messages) = futures::channel::mpsc::unbounded::<String>();
    let view = match crate::video_player::View::build(path.clone(), labels.to_string(), sender, window) {
      Ok(view) => std::rc::Rc::new(view),
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    };
    let task = cx.spawn_in(window, async move |this, cx| {
      while let Some(message) = messages.next().await {
        if this.update_in(cx, |this, window, cx| this.run_video_message(&message, window, cx)).is_err() {
          break;
        }
      }
    });
    // This is the focus of the window's own view; the keyboard of the system stays with the player.
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    self.video_preview = Some(VideoPreview { path, view, focus, previous, entered_fullscreen: false, _messages: task });
    cx.notify();
  }

  /// Other systems play a video in their own program.
  #[cfg(not(target_os = "macos"))]
  pub(super) fn show_video(&mut self, path: PathBuf, _: &mut Window, cx: &mut Context<Self>) {
    cx.open_with_system(&path);
  }

  /// Carries out what the player asked for.
  #[cfg(target_os = "macos")]
  fn run_video_message(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(shown) = self.video_preview.as_mut() else { return };
    let path = shown.path.clone();
    match message {
      "close" => self.close_video(window, cx),
      "fullscreen" => {
        // A window that was full screen already stays so when the player closes.
        shown.entered_fullscreen = !window.is_fullscreen();
        window.toggle_fullscreen();
      }
      // The save panel and the other program are the system's, so the player stays as it is.
      "download" => Self::download_copy(path, "videoPlayerSaveFailed", window, cx),
      "external" => {
        self.close_video(window, cx);
        cx.open_with_system(&path);
      }
      _ => {}
    }
  }

  /// Puts the player away and returns the keyboard to where it was; nothing without one.
  pub(super) fn close_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    #[cfg(target_os = "macos")]
    if let Some(shown) = self.video_preview.take() {
      if shown.entered_fullscreen && window.is_fullscreen() {
        window.toggle_fullscreen();
      }
      let back = shown.previous.unwrap_or_else(|| self.focus_handle.clone());
      window.focus(&back, cx);
      cx.notify();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, cx);
  }

  /// The black ground of the player, which follows the size of the window and gives its place to the web view.
  pub(super) fn render_video_preview(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    #[cfg(target_os = "macos")]
    {
      let shown = self.video_preview.as_ref()?;
      let view = shown.view.clone();
      // A dialog must not be hidden behind the player.
      let covered = window.has_active_dialog(cx);
      let place = canvas(
        move |bounds, _, _| {
          view.set_bounds(bounds);
          view.set_visible(!covered);
        },
        |_, _, _, _| {},
      )
      .size_full();
      let ground = div()
        .id("video-preview")
        .key_context("VideoPreview")
        .track_focus(&shown.focus)
        .absolute()
        .inset_0()
        .occlude()
        .bg(gpui_kit::black())
        .child(place);
      Some(deferred(ground).with_priority(4).into_any_element())
    }
    #[cfg(not(target_os = "macos"))]
    {
      let _ = (window, cx);
      None
    }
  }
}
