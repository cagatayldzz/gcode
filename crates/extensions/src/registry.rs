//! The extensions that are compiled into the app, listed once at startup by the application crate.

use crate::{Extension, Info};
use std::sync::Arc;

/// A sketch of an extension that is not built yet: it is listed as "Coming soon" and does nothing.
struct Planned(Info);

impl Extension for Planned {
  /// The description of the sketch.
  fn info(&self) -> &Info {
    &self.0
  }
}

/// A sketch of an extension that is only announced.
pub fn planned(info: Info) -> Arc<dyn Extension> {
  Arc::new(Planned(info.planned()))
}

/// Every extension the app was built with, in the order they are listed.
#[derive(Clone, Default)]
pub struct Registry {
  extensions: Vec<Arc<dyn Extension>>,
}

impl Registry {
  /// A registry of these extensions.
  pub fn new(extensions: impl IntoIterator<Item = Arc<dyn Extension>>) -> Self {
    Self { extensions: extensions.into_iter().collect() }
  }

  /// All extensions, in the order they were registered.
  pub fn all(&self) -> &[Arc<dyn Extension>] {
    &self.extensions
  }

  /// The extension with this id.
  pub fn get(&self, id: &str) -> Option<&Arc<dyn Extension>> {
    self.extensions.iter().find(|extension| extension.info().id == id)
  }
}
