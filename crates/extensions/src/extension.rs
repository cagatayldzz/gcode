//! The trait every extension implements, and the panel it may add to the activity bar.

use crate::{Info, Panel};

/// A button of the activity bar with the sidebar view and the page in the main area that belong to it. The view and the page are drawn
/// by the app from what the [`Panel`] returns.
#[derive(Clone, Copy)]
pub struct PanelSpec {
  /// Unique within the extension; with the extension's id it names the button in the activity bar layout.
  pub id: &'static str,
  pub title: &'static str,
  /// An icon the app has (`icons/…`).
  pub icon: &'static str,
  /// Makes the panel, once per window that shows it.
  pub create: fn() -> Box<dyn Panel>,
}

/// An extension that is compiled into the app.
pub trait Extension: Send + Sync {
  /// What the extension is.
  fn info(&self) -> &Info;

  /// The panel it adds to the activity bar, if any.
  fn panel(&self) -> Option<PanelSpec> {
    None
  }
}
