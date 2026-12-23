//! Local fixtures and controls for simulating workflows in the desktop workspace.

mod update_control;

pub use update_control::{rail_badge, update_control, UpdatePhase};

/// Identifies an isolated debug process with simulated services.
pub struct Simulation;

// Store simulation mode on the app so every window uses the same service behavior.
impl gpui_kit::Global for Simulation {}

/// Whether the current application is running a simulation.
pub fn is_active(cx: &gpui_kit::App) -> bool {
  cfg!(debug_assertions) && cx.has_global::<Simulation>()
}

/// Supplies the release shown by the updater scenario, with no network destinations.
pub fn update_release() -> ws_updater::Release {
  ws_updater::Release {
    version: "99.0.0".into(),
    tag: "simulated-update".into(),
    notes: "Sample update for the simulator.".into(),
    page_url: String::new(),
    archive_name: String::new(),
    archive_url: String::new(),
    checksums_url: String::new(),
    signature_url: None,
  }
}

/// The staged update phases and their simulated durations.
pub const UPDATE_TIMELINE: [(std::time::Duration, ws_updater::Stage); 2] =
  [(std::time::Duration::from_secs(2), ws_updater::Stage::Downloading), (std::time::Duration::from_secs(1), ws_updater::Stage::Verifying)];
