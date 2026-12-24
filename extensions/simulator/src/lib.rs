//! Simulator: browse and launch iOS simulators and Android virtual devices, and set up the Android emulator without Android Studio.
//! Nothing here is chosen by the interface: the tools it runs and their arguments are fixed in this crate, and a device is only
//! opened or deleted when it is in the list that was just read.

pub mod android;
pub mod apksim;
pub mod ios;
mod manage;
mod panel;
pub mod setup;

pub use ios::IosDevice;
pub use panel::{Backend, SimulatorPanel, System};

use std::sync::Arc;
use ws_extensions::{Extension, Info, PanelSpec};

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "simulator",
  "Simulator",
  "Browse and launch iOS simulators and Android virtual devices. Set up Android Emulator without Android Studio on macOS.",
  "Community",
  "0.4.0",
  "icons/smartphone.svg",
)
.contributes(&["Activity bar: Simulator"]);

/// The Simulator extension.
pub struct Simulator;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Simulator)
}

impl Extension for Simulator {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }

  /// The button of the activity bar, with the device list in its sidebar.
  fn panel(&self) -> Option<PanelSpec> {
    Some(PanelSpec { id: "simulator", title: "Simulator", icon: "icons/smartphone.svg", create: || Box::new(SimulatorPanel::new(Arc::new(System))) })
  }
}
