//! The device picker: the iOS simulators and Android virtual devices in the sidebar, and what choosing one does.

use crate::{android, ios, setup::AndroidSetup, IosDevice};
use std::sync::Arc;
use ws_extensions::{ButtonStyle, Effect, Event, Fields, Gap, Host, ItemAction, Node, Panel, Task, TextStyle, Tone, View};

/// The devices and tools the panel works with; [`System`] is the machine's own, tests use a stand-in.
pub trait Backend: Send + Sync {
  /// The iOS devices Xcode lists.
  fn ios_devices(&self) -> Result<Vec<IosDevice>, String>;
  /// Boots an iOS device and opens it in Apple's Simulator.
  fn open_ios(&self, id: &str) -> Result<(), String>;
  /// Deletes a stopped iOS device.
  fn delete_ios(&self, id: &str) -> Result<(), String>;
  /// The names of the Android virtual devices.
  fn android_devices(&self) -> Result<Vec<String>, String>;
  /// Starts an Android virtual device and waits until it has booted.
  fn open_android(&self, name: &str) -> Result<(), String>;
  /// Deletes a stopped Android virtual device.
  fn delete_android(&self, name: &str) -> Result<(), String>;
  /// The job that sets up the Android emulator.
  fn android_setup(&self) -> Result<Arc<dyn Task>, String>;
}

/// The simulators and the Android SDK of this machine.
pub struct System;

impl Backend for System {
  fn ios_devices(&self) -> Result<Vec<IosDevice>, String> {
    ios::simulator_devices()
  }

  fn open_ios(&self, id: &str) -> Result<(), String> {
    ios::open_simulator(id)
  }

  fn delete_ios(&self, id: &str) -> Result<(), String> {
    ios::delete(id)
  }

  fn android_devices(&self) -> Result<Vec<String>, String> {
    android::devices(&android::emulator_path())
  }

  fn open_android(&self, name: &str) -> Result<(), String> {
    android::open(&android::emulator_path(), name)
  }

  fn delete_android(&self, name: &str) -> Result<(), String> {
    android::delete(&android::emulator_path(), name)
  }

  fn android_setup(&self) -> Result<Arc<dyn Task>, String> {
    if cfg!(target_os = "macos") {
      Ok(Arc::new(AndroidSetup))
    } else {
      Err("Android setup is currently available on macOS only.".into())
    }
  }
}

/// The prefix that tells an Android row from an iOS row; Android devices are named, so their ids need it to avoid colliding with UDIDs.
const ANDROID_PREFIX: &str = "android:";

/// The state of the picker.
pub struct SimulatorPanel {
  backend: Arc<dyn Backend>,
  ios: Vec<IosDevice>,
  android: Vec<String>,
  error: String,
  android_error: String,
  loaded: bool,
  /// The id of the row that was last opened.
  selected: String,
}

impl SimulatorPanel {
  /// A picker for the devices of `backend`.
  pub fn new(backend: Arc<dyn Backend>) -> Self {
    Self { backend, ios: Vec::new(), android: Vec::new(), error: String::new(), android_error: String::new(), loaded: false, selected: String::new() }
  }

  /// Reads both platforms; a missing Android SDK must not hide the devices of the other platform.
  fn load(&mut self) {
    self.loaded = true;
    (self.ios, self.error) = match self.backend.ios_devices() {
      Ok(devices) => (devices, String::new()),
      Err(message) => (Vec::new(), message),
    };
    (self.android, self.android_error) = match self.backend.android_devices() {
      Ok(devices) => (devices, String::new()),
      Err(message) => (Vec::new(), message),
    };
  }

  /// Opens the device whose row was chosen, only if the list that was read has it.
  fn open(&mut self, id: &str) {
    if let Some(name) = id.strip_prefix(ANDROID_PREFIX) {
      if self.android.iter().any(|device| device == name) {
        match self.backend.open_android(name) {
          Ok(()) => {
            self.selected = id.to_string();
            self.android_error.clear();
          }
          Err(message) => self.android_error = message,
        }
      }
    } else if self.ios.iter().any(|device| device.id == id) {
      match self.backend.open_ios(id) {
        Ok(()) => {
          self.selected = id.to_string();
          // The state of the device changed, so the list is read again.
          self.load();
        }
        Err(message) => self.error = message,
      }
    }
  }

  /// Deletes the device whose row's menu action was confirmed, and reads the list again.
  fn delete(&mut self, id: &str) -> Vec<Effect> {
    let (result, done) = match id.strip_prefix(ANDROID_PREFIX) {
      Some(name) => (self.backend.delete_android(name), "Android device deleted."),
      None => (self.backend.delete_ios(id), "iOS device deleted."),
    };
    self.load();
    vec![match result {
      Ok(()) => Effect::Notify(done.into()),
      Err(message) => Effect::Error(message),
    }]
  }

  /// A heading for a platform's rows; the count follows once discovery has succeeded.
  fn section(title: &str, count: usize, ready: bool) -> Node {
    Node::heading(title, if ready { count.to_string() } else { String::new() })
  }

  /// An inline status with an optional setup action, instead of a large empty-state illustration.
  fn status(title: &str, description: &str, setup: bool) -> Node {
    let mut children = vec![Node::text(title).style(TextStyle::Bold), Node::text(description).style(TextStyle::Small).tone(Tone::Muted)];
    if setup {
      children.push(Node::row([Node::button("android-setup")
        .label("Set up Android Emulator")
        .button_style(ButtonStyle::Primary)
        .tooltip("Install Android SDK tools without Android Studio")]));
    }
    Node::column(children).gap(Gap::Small).pad()
  }

  /// The rows of the iOS devices.
  fn ios_rows(&self) -> Vec<Node> {
    let can_delete = cfg!(target_os = "macos");
    self
      .ios
      .iter()
      .map(|device| {
        Node::item(device.id.clone(), device.name.clone())
          .subtitle(format!("{} · {}", device.runtime_label(), device.state))
          .icon("icons/smartphone.svg")
          .selected(self.selected == device.id)
          .menu(can_delete.then(|| delete_action(&device.name)).filter(|_| ios::is_device_id(&device.id)))
      })
      .collect()
  }

  /// The rows of the Android devices.
  fn android_rows(&self) -> Vec<Node> {
    self
      .android
      .iter()
      .map(|name| {
        let id = format!("{ANDROID_PREFIX}{name}");
        Node::item(id.clone(), name.clone())
          .subtitle("Android virtual device")
          .icon("icons/smartphone.svg")
          .selected(self.selected == id)
          .menu([delete_action(name)])
      })
      .collect()
  }
}

/// The context menu action that deletes a device, after the user confirms it.
fn delete_action(name: &str) -> ItemAction {
  ItemAction::new("delete", "Delete Device…").icon("icons/trash-2.svg").confirm(
    format!("Delete {name}?"),
    "This permanently deletes the virtual device and its data, including installed apps and snapshots.",
    "Delete",
  )
}

impl Panel for SimulatorPanel {
  /// Refreshes the devices on entry and boots a device only after the user selects it.
  fn update(&mut self, event: &Event, _: &Fields, _: &dyn Host) -> Vec<Effect> {
    match event {
      Event::Init => self.load(),
      Event::Click(id) if id == "refresh" => self.load(),
      Event::Click(id) if id == "android-setup" => match self.backend.android_setup() {
        Ok(task) => return vec![Effect::Task(task)],
        Err(message) => self.android_error = message,
      },
      Event::Select(id) => self.open(id),
      Event::Menu { item, action } if action == "delete" => return self.delete(item),
      _ => {}
    }
    Vec::new()
  }

  /// The sidebar with both platforms.
  fn view(&self) -> View {
    let ios_rows = self.ios_rows();
    let ios_content = if !self.error.is_empty() && !ios_rows.is_empty() {
      Node::column([Self::status("Could not open iOS Simulator", &self.error, false), Node::list(ios_rows.clone())]).gap(Gap::None)
    } else if !self.error.is_empty() {
      Self::status("iOS Simulator unavailable", &self.error, false)
    } else if !self.loaded {
      Node::spinner("Loading devices…")
    } else if ios_rows.is_empty() {
      Self::status("No iOS devices", "Install an iOS simulator runtime and create a device in Xcode.", false)
    } else {
      Node::list(ios_rows.clone())
    };
    let android_rows = self.android_rows();
    let android_content = if !self.android_error.is_empty() && !android_rows.is_empty() {
      Node::column([Self::status("Could not open Android Emulator", &self.android_error, false), Node::list(android_rows.clone())]).gap(Gap::None)
    } else if !self.android_error.is_empty() {
      Self::status("Android Emulator unavailable", &self.android_error, true)
    } else if !self.loaded {
      Node::spinner("Loading devices…")
    } else if android_rows.is_empty() {
      Self::status("No Android devices", "Run setup to install the required tools and create a device.", true)
    } else {
      Node::list(android_rows.clone())
    };
    View::sidebar(
      Node::column([
        Node::column([Node::row([
          Node::text("Simulator").style(TextStyle::Bold),
          Node::button("refresh").icon("icons/refresh-cw.svg").tooltip("Refresh devices").button_style(ButtonStyle::Ghost),
        ])
        .between()])
        .pad(),
        Node::divider(),
        Node::scroll(
          "devices",
          [Node::column([
            Self::section("iOS devices", ios_rows.len(), self.loaded && (self.error.is_empty() || !ios_rows.is_empty())),
            ios_content,
            Self::section("Android devices", android_rows.len(), self.loaded && (self.android_error.is_empty() || !android_rows.is_empty())),
            android_content,
          ])
          .gap(Gap::None)],
        ),
      ])
      .gap(Gap::None),
    )
  }

  /// Shows what is happening on the row of a device: its emulator booting, a simulator opening, or the device being deleted.
  fn pending(&self, event: &Event) -> Option<&'static str> {
    match event {
      Event::Select(id) if id.starts_with(ANDROID_PREFIX) => Some("Starting…"),
      Event::Select(_) => Some("Opening…"),
      Event::Menu { action, .. } if action == "delete" => Some("Deleting…"),
      _ => None,
    }
  }
}
