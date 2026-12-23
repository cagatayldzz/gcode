//! Automations: ready-made and scheduled tasks for coding agents. The page and the schedule work with conversations, accounts and
//! trust, which the panel contract does not offer, so they live in the interface crate and run only while this extension is on.

use std::sync::Arc;
use ws_extensions::{Extension, Info};

/// The id the interface asks for to know whether automations are switched on.
pub const ID: &str = "automations";

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  ID,
  "Automations",
  "Ready-made and scheduled tasks that run in your coding agents.",
  "gcode",
  "0.1.0",
  "icons/calendar-clock.svg",
)
.contributes(&["Activity bar: Automations"]);

/// The Automations extension.
struct Automations;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Automations)
}

impl Extension for Automations {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }
}
