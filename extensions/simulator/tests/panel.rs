//! The device picker, against a stand-in for the simulators and the Android SDK.

use serde_json::Value;
use std::sync::{Arc, Mutex};
use ws_extensions::{Effect, Event, Fields, Host, Node, Panel as _, Repository, Task};
use ws_simulator::{Backend, IosDevice, SimulatorPanel};

/// A host with no repository, which the picker never asks anything of.
struct NoHost;

impl Host for NoHost {
  fn repository(&self) -> Option<Repository> {
    None
  }

  fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
    Err("not supported".into())
  }
}

/// Devices that exist only in memory; what was opened and deleted is recorded.
struct Devices {
  android_available: bool,
  android_running: bool,
  default: Mutex<Option<String>>,
  log: Mutex<Vec<String>>,
}

impl Devices {
  /// A stand-in with one iOS device and, when `android_available`, one Android device.
  fn new(android_available: bool) -> Arc<Self> {
    Arc::new(Self { android_available, android_running: false, default: Mutex::default(), log: Mutex::default() })
  }

  /// What was done so far.
  fn log(&self) -> Vec<String> {
    self.log.lock().unwrap().clone()
  }
}

impl Backend for Devices {
  fn ios_devices(&self) -> Result<Vec<IosDevice>, String> {
    Ok(vec![IosDevice {
      id: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(),
      name: "iPhone".into(),
      state: "Shutdown".into(),
      runtime: "com.apple.CoreSimulator.SimRuntime.iOS-18-0".into(),
    }])
  }

  fn open_ios(&self, id: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("open {id}"));
    Ok(())
  }

  fn stop_ios(&self, id: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("stop {id}"));
    Ok(())
  }

  fn delete_ios(&self, id: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("delete {id}"));
    Ok(())
  }

  fn android_devices(&self) -> Result<Vec<String>, String> {
    if self.android_available {
      Ok(vec!["Pixel_API_35".into()])
    } else {
      Err("Android SDK unavailable".into())
    }
  }

  fn open_android(&self, name: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("open android:{name}"));
    Ok(())
  }

  fn running_android(&self) -> Vec<String> {
    if self.android_running {
      vec!["Pixel_API_35".into()]
    } else {
      Vec::new()
    }
  }

  fn stop_android(&self, name: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("stop android:{name}"));
    Ok(())
  }

  fn delete_android(&self, name: &str) -> Result<(), String> {
    self.log.lock().unwrap().push(format!("delete android:{name}"));
    Ok(())
  }

  fn default_device(&self) -> Option<String> {
    self.default.lock().unwrap().clone()
  }

  fn set_default_device(&self, id: Option<&str>) -> Result<(), String> {
    *self.default.lock().unwrap() = id.map(str::to_string);
    Ok(())
  }

  fn android_setup(&self) -> Result<Arc<dyn Task>, String> {
    self.log.lock().unwrap().push("setup".into());
    Err("setup is not run in this test".into())
  }
}

/// Everything the sidebar says, as one string, and the ids of its rows.
fn shown(panel: &SimulatorPanel) -> (String, Vec<String>) {
  let mut text = String::new();
  let mut rows = Vec::new();
  panel.view().sidebar.walk(&mut |node| match node {
    Node::Text { text: line, .. } => text += &format!("{line}\n"),
    Node::Heading { text: line, count } => text += &format!("{line} {count}\n"),
    Node::Item { id, title, subtitle, .. } => {
      text += &format!("{title} {subtitle}\n");
      rows.push(id.clone());
    }
    _ => {}
  });
  (text, rows)
}

/// Sends one event to the panel.
fn send(panel: &mut SimulatorPanel, event: Event) -> Vec<Effect> {
  panel.update(&event, &Fields::default(), &NoHost)
}

/// Both platforms are listed with their counts, and only a listed device is opened.
#[test]
fn lists_both_platforms_and_opens_only_listed_devices() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let (text, rows) = shown(&panel);
  assert!(text.contains("iPhone iOS 18.0 · Shutdown") && text.contains("iOS devices 1") && text.contains("Android devices 1"));
  assert_eq!(rows, ["AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE", "android:Pixel_API_35"]);
  for id in ["unknown", "android:unknown"] {
    send(&mut panel, Event::Select(id.into()));
  }
  assert!(devices.log().is_empty());
  send(&mut panel, Event::Select("AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into()));
  send(&mut panel, Event::Select("android:Pixel_API_35".into()));
  assert_eq!(devices.log(), ["open AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE", "open android:Pixel_API_35"]);
}

/// A missing Android SDK does not hide an available iOS simulator, and offers the setup.
#[test]
fn android_failure_keeps_ios_devices_visible_and_offers_setup() {
  let mut panel = SimulatorPanel::new(Devices::new(false));
  send(&mut panel, Event::Init);
  let (text, _) = shown(&panel);
  assert!(text.contains("iPhone") && text.contains("Android Emulator unavailable"));
  let mut setup = false;
  panel.view().sidebar.walk(&mut |node| setup |= matches!(node, Node::Button { id, .. } if id == "android-setup"));
  assert!(setup);
}

/// The setup button asks the backend for the job and shows why it cannot start when it refuses.
#[test]
fn the_setup_button_asks_the_backend() {
  let devices = Devices::new(false);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  assert!(send(&mut panel, Event::Click("android-setup".into())).is_empty());
  assert_eq!(devices.log(), ["setup"]);
  assert!(shown(&panel).0.contains("setup is not run in this test"));
}

/// Deleting a device is a menu action of its row, and the list is read again afterwards.
#[test]
fn a_confirmed_deletion_reaches_the_backend_for_each_platform() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let effects = send(&mut panel, Event::Menu { item: "android:Pixel_API_35".into(), action: "delete".into() });
  assert!(matches!(effects.as_slice(), [Effect::Notify(message)] if message == "Android device deleted."));
  send(&mut panel, Event::Menu { item: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(), action: "delete".into() });
  assert_eq!(devices.log(), ["delete android:Pixel_API_35", "delete AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"]);
}

/// An Android row shows "Starting…" while its emulator boots; an iOS row does not.
#[test]
fn android_rows_show_that_they_are_starting() {
  let panel = SimulatorPanel::new(Devices::new(true));
  assert_eq!(panel.pending(&Event::Select("android:Pixel_API_35".into())), Some("Starting…"));
  assert_eq!(panel.pending(&Event::Select("AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into())), Some("Opening…"));
}

/// The page of the main area lists the devices of both platforms, each with a button that starts it, and a button that reads them again.
#[test]
fn page_has_a_button_for_each_device_and_one_to_refresh() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let mut buttons = Vec::new();
  panel.view().page.expect("the panel has a page").walk(&mut |node| {
    if let Node::Button { id, label, .. } = node {
      buttons.push((id.clone(), label.clone()));
    }
  });
  assert!(buttons.contains(&("open:AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(), String::new())));
  assert!(buttons.contains(&("open:android:Pixel_API_35".into(), String::new())));
  assert!(buttons.iter().any(|(id, _)| id == "refresh"));
  // The button of either row asks the app to show that device itself, which starts it there.
  let effects = send(&mut panel, Event::Click("open:android:Pixel_API_35".into()));
  assert!(matches!(effects.as_slice(), [Effect::ShowDevice { id, name, .. }] if id == "android:Pixel_API_35" && name == "Pixel_API_35"));
  let effects = send(&mut panel, Event::Click("open:AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into()));
  assert!(matches!(effects.as_slice(), [Effect::ShowDevice { name, .. }] if name == "iPhone"));
  assert!(devices.log().is_empty());
}

/// The delete button of a row asks first, and only then removes the device.
#[test]
fn the_delete_button_asks_before_it_deletes() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let mut asked = false;
  panel.view().page.expect("the panel has a page").walk(&mut |node| {
    if let Node::Button { id, confirm, .. } = node {
      if id == "delete:android:Pixel_API_35" {
        asked = confirm.is_some();
      }
    }
  });
  assert!(asked);
  send(&mut panel, Event::Click("delete:android:Pixel_API_35".into()));
  assert_eq!(devices.log(), ["delete android:Pixel_API_35"]);
}

/// The stop button of a device's row turns that iOS device off and reads the list again.
#[test]
fn the_stop_button_reaches_the_backend() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let effects = send(&mut panel, Event::Click("stop:AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into()));
  assert!(matches!(effects.as_slice(), [Effect::Notify(message)] if message == "Device turned off."));
  assert_eq!(devices.log(), ["stop AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"]);
  assert_eq!(panel.pending(&Event::Click("stop:x".into())), Some("Turning off…"));
}

/// The button whose work is running names its row, which the window fades under a bar.
#[test]
fn a_device_button_marks_its_row_while_it_works() {
  let panel = SimulatorPanel::new(Devices::new(true));
  let delete = Event::Click("delete:android:Pixel_API_35".into());
  assert_eq!(panel.pending_row(&delete).as_deref(), Some("delete:android:Pixel_API_35"));
  assert_eq!(panel.pending(&delete), Some("Deleting…"));
  assert_eq!(panel.pending_row(&Event::Click("refresh".into())), None);
}

/// A running Android device can be stopped and restarted from its row, and is not offered for deletion.
#[test]
fn a_running_android_device_is_stopped_and_restarted() {
  let devices = Arc::new(Devices { android_available: true, android_running: true, default: Mutex::default(), log: Mutex::default() });
  let mut panel = SimulatorPanel::new(devices.clone());
  send(&mut panel, Event::Init);
  let mut buttons = Vec::new();
  panel.view().page.expect("the panel has a page").walk(&mut |node| {
    if let Node::Button { id, .. } = node {
      buttons.push(id.clone());
    }
  });
  assert!(buttons.contains(&"stop:android:Pixel_API_35".into()) && buttons.contains(&"restart:android:Pixel_API_35".into()));
  assert!(!buttons.contains(&"delete:android:Pixel_API_35".into()));
  send(&mut panel, Event::Click("stop:android:Pixel_API_35".into()));
  // A restart turns the device off and then shows it, which starts it again.
  let effects = send(&mut panel, Event::Click("restart:android:Pixel_API_35".into()));
  assert!(matches!(effects.as_slice(), [Effect::ShowDevice { id, .. }] if id == "android:Pixel_API_35"));
  assert_eq!(devices.log(), ["stop android:Pixel_API_35", "stop android:Pixel_API_35"]);
}

/// A row's star keeps the default device, which opening the pane shows; pressed again, there is none.
#[test]
fn the_default_device_is_kept_and_shown_when_the_pane_opens() {
  let devices = Devices::new(true);
  let mut panel = SimulatorPanel::new(devices.clone());
  assert!(send(&mut panel, Event::Click("open-default".into())).is_empty());
  send(&mut panel, Event::Click("default:android:Pixel_API_35".into()));
  assert_eq!(devices.default_device().as_deref(), Some("android:Pixel_API_35"));
  // A panel made later reads the choice back.
  let mut later = SimulatorPanel::new(devices.clone());
  let effects = send(&mut later, Event::Click("open-default".into()));
  assert!(matches!(effects.as_slice(), [Effect::ShowDevice { id, .. }] if id == "android:Pixel_API_35"));
  send(&mut later, Event::Click("default:android:Pixel_API_35".into()));
  assert_eq!(devices.default_device(), None);
}
