//! The player of a video: a page of its own in the system's web view, which decodes everything the system can. The page and the
//! video reach it through a scheme only this view knows, so nothing else on the computer can be read through it.

use std::{
  io::{Read as _, Seek as _, SeekFrom},
  path::Path,
};

/// The most bytes of a video given in one answer; the player asks again for what follows.
const CHUNK: u64 = 4 * 1024 * 1024;

/// A piece of the video: its bytes, where they start and how long the whole file is.
#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
  pub bytes: Vec<u8>,
  pub start: u64,
  pub total: u64,
}

/// The first and last byte asked for by a `Range` header in a file of `total` bytes, cut to one chunk. Without a header the file is
/// read from its start; a range that lies outside of it gives nothing.
pub fn span(range: Option<&str>, total: u64) -> Option<(u64, u64)> {
  let last = total.checked_sub(1)?;
  let (start, end) = match range {
    None => (0, last),
    Some(range) => {
      let (start, end) = range.strip_prefix("bytes=")?.split(',').next()?.trim().split_once('-')?;
      match (start, end) {
        // `-N` asks for the last N bytes.
        ("", count) => (total.saturating_sub(count.parse().ok()?), last),
        (start, "") => (start.parse().ok()?, last),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(last)),
      }
    }
  };
  (start <= end).then(|| (start, end.min(start.saturating_add(CHUNK - 1))))
}

/// Reads the piece of the video at `path` that `range` asks for; `None` when the range does not fit the file.
pub fn piece(path: &Path, range: Option<&str>) -> std::io::Result<Option<Piece>> {
  let mut file = std::fs::File::open(path)?;
  let total = file.metadata()?.len();
  let Some((start, end)) = span(range, total) else { return Ok(None) };
  file.seek(SeekFrom::Start(start))?;
  let mut bytes = Vec::new();
  file.take(end - start + 1).read_to_end(&mut bytes)?;
  Ok(Some(Piece { bytes, start, total }))
}

/// The kind of video by its extension, which the web view needs to choose its decoder.
pub fn media_type(path: &Path) -> &'static str {
  match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
    "mov" => "video/quicktime",
    "webm" => "video/webm",
    "mkv" => "video/x-matroska",
    "avi" => "video/x-msvideo",
    _ => "video/mp4",
  }
}

#[cfg(target_os = "macos")]
pub(crate) use native::View;

/// The web view and what it is served, through `wry`.
#[cfg(target_os = "macos")]
mod native {
  use super::{media_type, piece};
  use crate::strings::trf;
  use futures::channel::mpsc::UnboundedSender;
  use gpui_kit::{Bounds, Pixels, Window};
  use std::{borrow::Cow, path::PathBuf};
  use wry::{
    dpi::{LogicalPosition, LogicalSize},
    http::{header, Request, Response, StatusCode},
    Rect, WebView, WebViewBuilder,
  };

  /// The scheme the player is loaded from, and its address.
  const SCHEME: &str = "player";
  const PAGE: &str = "player://local/player.html";

  /// The files of the page, carried in the program.
  const HTML: &str = include_str!("video_player/player.html");
  const STYLE: &str = include_str!("video_player/player.css");
  const SCRIPT: &str = include_str!("video_player/player.js");

  /// An answer with a body of the given kind.
  fn answer(status: StatusCode, kind: &str, body: impl Into<Cow<'static, [u8]>>) -> Response<Cow<'static, [u8]>> {
    let mut response = Response::new(body.into());
    *response.status_mut() = status;
    if let Ok(kind) = header::HeaderValue::from_str(kind) {
      response.headers_mut().insert(header::CONTENT_TYPE, kind);
    }
    response
  }

  /// What the page asked for: one of its own files, the words it shows or a piece of the video.
  fn serve(request: &Request<Vec<u8>>, video: &std::path::Path, labels: &str) -> Response<Cow<'static, [u8]>> {
    match request.uri().path() {
      "/player.html" => answer(StatusCode::OK, "text/html; charset=utf-8", HTML.as_bytes()),
      "/player.css" => answer(StatusCode::OK, "text/css", STYLE.as_bytes()),
      "/player.js" => answer(StatusCode::OK, "text/javascript", SCRIPT.as_bytes()),
      "/labels" => answer(StatusCode::OK, "application/json", labels.to_string().into_bytes()),
      "/video" => {
        let range = request.headers().get(header::RANGE).and_then(|range| range.to_str().ok());
        match piece(video, range) {
          Ok(Some(piece)) => {
            let end = piece.start + piece.bytes.len() as u64 - 1;
            let content_range = format!("bytes {}-{end}/{}", piece.start, piece.total);
            let mut response = answer(StatusCode::PARTIAL_CONTENT, media_type(video), piece.bytes);
            response.headers_mut().insert(header::ACCEPT_RANGES, header::HeaderValue::from_static("bytes"));
            if let Ok(value) = header::HeaderValue::from_str(&content_range) {
              response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            response
          }
          Ok(None) => answer(StatusCode::RANGE_NOT_SATISFIABLE, "text/plain", Vec::new()),
          Err(error) => {
            ws_activity::error("video", || format!("could not read {}: {error}", video.display()));
            answer(StatusCode::NOT_FOUND, "text/plain", Vec::new())
          }
        }
      }
      _ => answer(StatusCode::NOT_FOUND, "text/plain", Vec::new()),
    }
  }

  /// The player on screen and where it was last put.
  pub(crate) struct View {
    web: WebView,
    at: std::cell::Cell<Bounds<Pixels>>,
  }

  impl View {
    /// A player of `video` over `window`. `labels` is the JSON of the words it shows; what it asks of the window arrives on
    /// `messages`. It has the keyboard from the start.
    pub(crate) fn build(video: PathBuf, labels: String, messages: UnboundedSender<String>, window: &mut Window) -> Result<Self, String> {
      let web = WebViewBuilder::new()
        .with_asynchronous_custom_protocol(SCHEME.to_string(), move |_, request, responder| {
          let (video, labels) = (video.clone(), labels.clone());
          // The file is read off the interface thread, so that a slow disk does not stop the window.
          std::thread::spawn(move || responder.respond(serve(&request, &video, &labels)));
        })
        .with_url(PAGE)
        .with_bounds(Rect {
          position: LogicalPosition::new(0., 0.).into(),
          // The first frame gives it its place; until then it covers nothing.
          size: LogicalSize::new(0., 0.).into(),
        })
        .with_ipc_handler(move |request| {
          let _ = messages.unbounded_send(request.into_body());
        })
        // The page never goes anywhere else.
        .with_navigation_handler(|url| url == PAGE)
        .with_background_color((0, 0, 0, 255))
        .with_autoplay(true)
        .with_focused(true)
        .build_as_child(window)
        .map_err(|error| trf("videoPlayerOpenFailed", &[&error]))?;
      let view = Self { web, at: Default::default() };
      view.focus();
      Ok(view)
    }

    /// Puts the player over `bounds` of the window.
    pub(crate) fn set_bounds(&self, bounds: Bounds<Pixels>) {
      if self.at.replace(bounds) == bounds {
        return;
      }
      let _ = self.web.set_bounds(Rect {
        position: LogicalPosition::new(f32::from(bounds.origin.x) as f64, f32::from(bounds.origin.y) as f64).into(),
        size: LogicalSize::new(f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64).into(),
      });
    }

    /// Gives the keyboard to the player.
    pub(crate) fn focus(&self) {
      if let Err(error) = self.web.focus() {
        ws_activity::error("video", || format!("could not give the player the keyboard: {error}"));
      }
    }

    /// Shows or hides the player, which would otherwise lie over a dialog.
    pub(crate) fn set_visible(&self, visible: bool) {
      if let Err(error) = self.web.set_visible(visible) {
        ws_activity::error("video", || format!("could not show or hide the player: {error}"));
      }
    }
  }

  /// A player that goes away stops its sound at once and gives the keyboard back to the window.
  impl Drop for View {
    fn drop(&mut self) {
      let _ = self.web.evaluate_script("document.getElementById('video').pause()");
      let _ = self.web.focus_parent();
    }
  }
}
