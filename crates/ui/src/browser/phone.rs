//! What a paired phone sees of a tab and does on its page. `ws_remote` decides what may leave the computer; this reads the page on
//! screen and says where in which window it is, so that only that window is pictured.

use super::Browser;
use gpui_kit::{App, Bounds, Pixels, Task};
use serde_json::Value;

/// A function that reads and drives the page for a phone.
#[cfg(target_os = "macos")]
const PHONE: &str = include_str!("phone.js");

// The page on screen, for a phone.
impl Browser {
  /// The window the page is on screen in, by the system's number, and where in it; `None` while the page is not shown.
  #[cfg(target_os = "macos")]
  pub(crate) fn surface(&self) -> Option<(isize, Bounds<Pixels>)> {
    let view = self.view.as_ref().filter(|view| view.shown())?;
    Some(view.in_window())
  }

  /// Only macOS shows pages in the app.
  #[cfg(not(target_os = "macos"))]
  pub(crate) fn surface(&self) -> Option<(isize, Bounds<Pixels>)> {
    None
  }

  /// Asks the page for one thing (see `phone.js`) and gives its answer, or the page's reason for refusing.
  #[cfg(target_os = "macos")]
  pub(crate) fn phone(&self, request: &Value, cx: &App) -> Task<Result<Value, String>> {
    let answer = self.evaluate(&format!("{}({request})", PHONE.trim_end()), cx);
    cx.foreground_executor().spawn(async move {
      let mut value: Value = serde_json::from_str(&answer.await?).map_err(|_| "The page could not be read.".to_string())?;
      match value.get("error").and_then(Value::as_str) {
        Some(error) => Err(error.to_string()),
        None => Ok(value["ok"].take()),
      }
    })
  }

  /// Only macOS shows pages in the app.
  #[cfg(not(target_os = "macos"))]
  pub(crate) fn phone(&self, _: &Value, _: &App) -> Task<Result<Value, String>> {
    Task::ready(Err("The page could not be read.".to_string()))
  }

  /// Whether a page is still on its way.
  pub(crate) fn busy(&self) -> bool {
    self.loading
  }

  /// Goes back, forward or loads the page again, for a phone.
  pub(crate) fn phone_travel(&mut self, action: &str, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) {
    let script = match action {
      "back" => super::BACK,
      "forward" => super::FORWARD,
      _ => super::RELOAD,
    };
    self.run(script, window, cx);
  }
}
