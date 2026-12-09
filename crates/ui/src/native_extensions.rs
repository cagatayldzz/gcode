//! Host integration for native companions that are shipped as part of the desktop build.

use crate::script_view::ScriptView;
use gpui_kit::{App, Entity, SharedString, Window};
use serde_json::Value;
use ws_extensions::{Bindings, Manifest};

/// The Simulator companion keeps its implementation with the rest of its package.
#[path = "../../../extensions/simulator/native/mod.rs"]
mod simulator;

/// Hooks a bundled companion can contribute to the shared script host.
pub(crate) struct NativeExtension {
  pub id: &'static str,
  pub permission: &'static str,
  pub register: fn(&mut Bindings<'_>),
  pub present: fn(&str, Entity<ScriptView>, &mut Window, &mut App),
  pub pending_label: fn(&str) -> Option<&'static str>,
  pub row_action: fn(&str, &str) -> Option<RowAction>,
}

/// A confirmed action on a contributed row, supplied only by trusted compiled companions.
#[derive(Clone)]
pub(crate) struct RowAction {
  pub label: &'static str,
  pub icon: &'static str,
  pub title: SharedString,
  pub description: &'static str,
  pub confirm: &'static str,
  pub success: &'static str,
  pub target: String,
  pub run: fn(&str) -> Result<(), String>,
  pub refresh: Value,
}

/// Match both extension identity and declared permission before exposing native hooks.
pub(crate) fn find(manifest: &Manifest) -> Option<&'static NativeExtension> {
  [&simulator::EXTENSION].into_iter().find(|extension| manifest.id == extension.id && manifest.allows(extension.permission))
}
