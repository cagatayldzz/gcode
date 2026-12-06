//! Exercise simulator permissions and the packaged device picker with a fake host.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use ws_extensions::{parse_manifest, Effect, Host, Script};

/// Records simulator launches without starting a real device.
#[derive(Default)]
struct FakeHost(Mutex<Vec<String>>);

/// Represents a machine that has iOS devices but no Android SDK.
struct MissingAndroid;

// Leave Android methods at their unavailable defaults to exercise independent platform errors.
impl Host for MissingAndroid {
  /// This fixture has no connected repository.
  fn repository(&self) -> Option<Value> {
    None
  }
  /// Repository access is not used by the simulator.
  fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
    Err("not supported".into())
  }
  /// Keep an iOS device available while Android discovery fails.
  fn simulator_devices(&self) -> Result<Value, String> {
    Ok(json!([{"id": "ios-1", "name": "iPhone", "state": "Booted", "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-0"}]))
  }
}

// Supply only the narrow simulator operations needed by the extension.
impl Host for FakeHost {
  /// This extension does not use a project repository.
  fn repository(&self) -> Option<Value> {
    None
  }

  /// Reject repository requests because they are outside this test.
  fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
    Err("not supported".into())
  }

  /// Return a predictable device for the picker.
  fn simulator_devices(&self) -> Result<Value, String> {
    Ok(json!([{"id": "device-1", "name": "iPhone", "state": "Shutdown", "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-0"}]))
  }

  /// Remember the selected device without launching a simulator.
  fn open_simulator(&self, id: &str) -> Result<(), String> {
    self.0.lock().unwrap().push(id.to_owned());
    Ok(())
  }

  /// Return a configured Android virtual device.
  fn android_devices(&self) -> Result<Value, String> {
    Ok(json!([{"id": "Pixel_API_35", "name": "Pixel_API_35"}]))
  }

  /// Remember the Android device selected by the user.
  fn open_android_emulator(&self, name: &str) -> Result<(), String> {
    self.0.lock().unwrap().push(format!("android:{name}"));
    Ok(())
  }

  /// Record an explicit request to open the interactive setup.
  fn setup_android_emulator(&self) -> Result<(), String> {
    self.0.lock().unwrap().push("android:setup".into());
    Ok(())
  }
}

/// Listing and launching work only for a package explicitly granted simulator access.
#[test]
fn simulator_extension_lists_devices_and_opens_only_the_selected_device() {
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/simulator");
  let mut manifest = parse_manifest(&std::fs::read_to_string(root.join("manifest.json")).unwrap()).unwrap();
  let source = std::fs::read_to_string(root.join("main.rhai")).unwrap();
  let host = Arc::new(FakeHost::default());
  let script = Script::load(&manifest, &source, host.clone()).unwrap();
  let initial = script.init().unwrap();
  let state = script.update(&initial, &json!({"kind":"init"})).unwrap().state;
  let view = format!("{:?}", script.view(&state).unwrap());
  assert!(view.contains("iPhone") && view.contains("iOS devices") && view.contains("Pixel_API_35") && view.contains("Android devices"));
  script.update(&state, &json!({"kind":"select", "id":"unknown"})).unwrap();
  assert!(host.0.lock().unwrap().is_empty());
  script.update(&state, &json!({"kind":"select", "id":"device-1"})).unwrap();
  script.update(&state, &json!({"kind":"select", "id":"android:unknown"})).unwrap();
  script.update(&state, &json!({"kind":"select", "id":"android:Pixel_API_35"})).unwrap();
  // The host prepares the installer and returns a request for the workspace to present it.
  let setup = script.update(&state, &json!({"kind":"click", "id":"android-setup"})).unwrap();
  assert_eq!(setup.effects, [Effect::AndroidSetup]);
  assert_eq!(*host.0.lock().unwrap(), ["device-1", "android:Pixel_API_35", "android:setup"]);
  manifest.permissions.clear();
  let unprivileged = Script::load(&manifest, &source, host).unwrap();
  let state = unprivileged.update(&unprivileged.init().unwrap(), &json!({"kind":"init"})).unwrap().state;
  assert_ne!(state["error"], "");
}

/// A missing Android SDK does not hide an available iOS simulator.
#[test]
fn android_discovery_failure_keeps_ios_devices_visible() {
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/simulator");
  let manifest = parse_manifest(&std::fs::read_to_string(root.join("manifest.json")).unwrap()).unwrap();
  let source = std::fs::read_to_string(root.join("main.rhai")).unwrap();
  let script = Script::load(&manifest, &source, Arc::new(MissingAndroid)).unwrap();
  let state = script.update(&script.init().unwrap(), &json!({"kind":"init"})).unwrap().state;
  assert_eq!(state["devices"][0]["name"], "iPhone");
  assert_ne!(state["android_error"], "");
  let view = format!("{:?}", script.view(&state).unwrap());
  assert!(view.contains("iPhone") && view.contains("Android Emulator unavailable"));
}
