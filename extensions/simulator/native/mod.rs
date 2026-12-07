//! The Simulator extension's trusted desktop companion.

use crate::{
  components::CenteredModal as _,
  native_extensions::{NativeExtension, RowAction},
  script_view::ScriptView,
};
use gpui_kit::{component::WindowExt as _, App, AppContext as _, Entity, ParentElement as _, Window};
use serde_json::json;
use ws_extensions::Bindings;

/// Android emulator tools and device operations.
mod android;
/// Apple device discovery and launch.
mod ios;
/// Interactive Android SDK setup.
mod setup_dialog;

/// Binds the installed Simulator package to its fixed native capabilities.
pub(super) static EXTENSION: NativeExtension =
  NativeExtension { id: "simulator", permission: "simulator", register, present, pending_label, row_action };

/// Expose narrowly scoped simulator operations to this package's Rhai script.
fn register(bindings: &mut Bindings<'_>) {
  bindings.query("simulator_devices", ios::simulator_devices);
  bindings.command("open_simulator", ios::open_simulator);
  bindings.query("android_devices", || {
    android::devices(&android::emulator_path())
      .map(|devices| json!(devices.into_iter().map(|name| json!({"id": name, "name": name})).collect::<Vec<_>>()))
  });
  bindings.command("open_android_emulator", |name| android::open(&android::emulator_path(), name));
  bindings.present("setup_android_emulator", "setup", android::prepare_setup);
}

/// Present the prepared installer over the extension’s device picker.
fn present(effect: &str, view: Entity<ScriptView>, window: &mut Window, cx: &mut App) {
  if effect != "setup" {
    return;
  }
  let dialog = cx.new(|_| setup_dialog::AndroidSetupDialog::new(view.downgrade()));
  window.open_dialog(cx, move |surface, window, _| {
    surface
      .centered_modal()
      .title("Set up Android Emulator")
      .width(window.rem_size() * 42.)
      .close_button(false)
      .overlay_closable(false)
      .keyboard(false)
      .child(dialog.clone())
  });
}

/// Display boot progress for Android rows while the selected device starts.
fn pending_label(id: &str) -> Option<&'static str> {
  id.starts_with("android:").then_some("Starting…")
}

/// Supply deletion for Android devices only, with an explicit data-loss confirmation.
fn row_action(id: &str) -> Option<RowAction> {
  let name = id.strip_prefix("android:")?;
  Some(RowAction {
    label: "Delete Device…",
    icon: "icons/trash-2.svg",
    title: format!("Delete {name}?").into(),
    description: "This permanently deletes the virtual device and its data, including installed apps and snapshots.",
    confirm: "Delete",
    success: "Android device deleted.",
    target: name.into(),
    run: |name| android::delete(&android::emulator_path(), name),
    refresh: json!({"kind": "click", "id": "refresh"}),
  })
}
