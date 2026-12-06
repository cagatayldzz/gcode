//! Exercise simulator permissions and the packaged device picker with a fake host.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use ws_extensions::{parse_manifest, Host, Script};

/// Records simulator launches without starting a real device.
#[derive(Default)]
struct FakeHost(Mutex<Vec<String>>);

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
  assert!(view.contains("iPhone") && view.contains("iOS devices"));
  script.update(&state, &json!({"kind":"select", "id":"unknown"})).unwrap();
  assert!(host.0.lock().unwrap().is_empty());
  script.update(&state, &json!({"kind":"select", "id":"device-1"})).unwrap();
  assert_eq!(*host.0.lock().unwrap(), ["device-1"]);
  manifest.permissions.clear();
  let unprivileged = Script::load(&manifest, &source, host).unwrap();
  let state = unprivileged.update(&unprivileged.init().unwrap(), &json!({"kind":"init"})).unwrap().state;
  assert_ne!(state["error"], "");
}
