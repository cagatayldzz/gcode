//! The device picker: the iOS simulators and Android virtual devices in the sidebar, and what choosing one does.

use crate::{
  android, apksim, ios,
  manage::{self, Manage},
  setup::{self, AndroidSetup},
  IosDevice,
};
use std::{
  path::{Path, PathBuf},
  sync::Arc,
};
use ws_devices::{AvdManager, Simctl};
use ws_extensions::{ButtonStyle, Effect, Event, Fields, Gap, Host, ItemAction, Node, Panel, Task, TextStyle, Tone, View};

/// The devices and tools the panel works with; [`System`] is the machine's own, tests use a stand-in.
pub trait Backend: Send + Sync {
  /// The iOS devices Xcode lists.
  fn ios_devices(&self) -> Result<Vec<IosDevice>, String>;
  /// Boots an iOS device and opens it in Apple's Simulator.
  fn open_ios(&self, id: &str) -> Result<(), String>;
  /// Turns a running iOS device off.
  fn stop_ios(&self, id: &str) -> Result<(), String>;
  /// Deletes a stopped iOS device.
  fn delete_ios(&self, id: &str) -> Result<(), String>;
  /// The names of the Android virtual devices.
  fn android_devices(&self) -> Result<Vec<String>, String>;
  /// Starts an Android virtual device and waits until it has booted.
  fn open_android(&self, name: &str) -> Result<(), String>;
  /// The names of the Android virtual devices that run now.
  fn running_android(&self) -> Vec<String> {
    Vec::new()
  }
  /// Turns a running Android virtual device off.
  fn stop_android(&self, _name: &str) -> Result<(), String> {
    Err("Turning Android devices off is not available on this machine.".into())
  }
  /// Deletes a stopped Android virtual device.
  fn delete_android(&self, name: &str) -> Result<(), String>;
  /// The tool that creates and configures iOS simulators; `None` where they cannot be.
  fn simctl(&self) -> Option<Simctl> {
    None
  }
  /// The managers that create and configure Android virtual devices; `None` where there is no SDK.
  fn avd_manager(&self) -> Option<AvdManager> {
    None
  }
  /// The id of the row of the device the user made the default, if there is one.
  fn default_device(&self) -> Option<String> {
    None
  }
  /// Keeps the default device; `None` leaves none.
  fn set_default_device(&self, _id: Option<&str>) -> Result<(), String> {
    Err("A default device cannot be kept here.".into())
  }
  /// The job that sets up the Android emulator.
  fn android_setup(&self) -> Result<Arc<dyn Task>, String>;
  /// Whether this machine can run an APK without an emulator.
  fn apk_runner(&self) -> bool {
    false
  }
  /// Whether `apksim` still has to be downloaded.
  fn apk_needs_setup(&self) -> bool {
    false
  }
  /// The dialog job that downloads `apksim` and then runs `apk`, when one is given.
  fn apk_task(&self, _apk: Option<&Path>) -> Result<Arc<dyn Task>, String> {
    Err("apksim is not available on this machine.".into())
  }
  /// Runs one APK without an emulator.
  fn run_apk(&self, _apk: &Path) -> Result<(), String> {
    Err("apksim is not available on this machine.".into())
  }
  /// The APK running without an emulator now.
  fn running_apk(&self) -> Option<PathBuf> {
    None
  }
  /// Stops the APK that runs without an emulator.
  fn stop_apk(&self) -> Result<(), String> {
    Err("No app is running.".into())
  }
  /// The newest APK built by the project at `project`.
  fn newest_apk(&self, project: &Path) -> Option<PathBuf> {
    apksim::newest_build(project)
  }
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

  fn stop_ios(&self, id: &str) -> Result<(), String> {
    ios::stop(id)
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

  fn running_android(&self) -> Vec<String> {
    android::running(&android::emulator_path())
  }

  fn stop_android(&self, name: &str) -> Result<(), String> {
    android::stop(&android::emulator_path(), name)
  }

  fn apk_runner(&self) -> bool {
    apksim::command_line_tool().is_some()
  }

  fn apk_needs_setup(&self) -> bool {
    !apksim::downloaded()
  }

  fn apk_task(&self, apk: Option<&Path>) -> Result<Arc<dyn Task>, String> {
    let tool = apksim::command_line_tool().ok_or("The Android command-line tool (`android`) was not found.")?;
    Ok(Arc::new(apksim::Prepare { tool, apk: apk.map(Path::to_path_buf) }))
  }

  fn run_apk(&self, apk: &Path) -> Result<(), String> {
    let tool = apksim::command_line_tool().ok_or("The Android command-line tool (`android`) was not found.")?;
    apksim::run(&tool, apk)
  }

  fn running_apk(&self) -> Option<PathBuf> {
    apksim::running()
  }

  fn stop_apk(&self) -> Result<(), String> {
    apksim::stop()
  }

  fn delete_android(&self, name: &str) -> Result<(), String> {
    android::delete(&android::emulator_path(), name)
  }

  fn default_device(&self) -> Option<String> {
    let id = std::fs::read_to_string(default_device_file()).ok()?;
    Some(id.trim().to_string()).filter(|id| !id.is_empty())
  }

  fn set_default_device(&self, id: Option<&str>) -> Result<(), String> {
    let file = default_device_file();
    let written = match id {
      Some(id) => std::fs::create_dir_all(file.parent().unwrap_or(Path::new("."))).and_then(|()| std::fs::write(&file, id)),
      // Nothing to remove is the state that was asked for.
      None => std::fs::remove_file(&file).or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) }),
    };
    written.map_err(|error| format!("Could not save the default device: {error}"))
  }

  fn simctl(&self) -> Option<Simctl> {
    cfg!(target_os = "macos").then(Simctl::default)
  }

  fn avd_manager(&self) -> Option<AvdManager> {
    let emulator = android::emulator_path();
    let root = emulator.parent().and_then(Path::parent).filter(|_| emulator.is_file())?;
    Some(AvdManager::at(root.to_path_buf(), android::avd_home()?))
  }

  fn android_setup(&self) -> Result<Arc<dyn Task>, String> {
    if cfg!(target_os = "macos") {
      Ok(Arc::new(AndroidSetup))
    } else {
      Err("Android setup is currently available on macOS only.".into())
    }
  }
}

/// Where the default device is kept: the devices belong to the machine, so one choice serves every project.
fn default_device_file() -> PathBuf {
  ws_storage::data_dir().join("simulator").join("default-device")
}

/// The prefix that tells an Android row from an iOS row; Android devices are named, so their ids need it to avoid colliding with UDIDs.
const ANDROID_PREFIX: &str = "android:";

/// The prefix of the id of a button on the device page that starts the device of the row after it.
const OPEN_PREFIX: &str = "open:";

/// The prefix of the id of a button on the device page that turns the device of the row off.
const STOP_PREFIX: &str = "stop:";

/// The prefix of the id of a button on the device page that turns the device of the row off and on again.
const RESTART_PREFIX: &str = "restart:";

/// The prefix of the id of the button that deletes the device of a row of the page.
const DELETE_PREFIX: &str = "delete:";

/// The prefix of the id of the button that makes the device of a row the default one, or no longer so.
const DEFAULT_PREFIX: &str = "default:";

/// The event the window sends when the pane opens, which shows the default device.
const OPEN_DEFAULT: &str = "open-default";

/// The id of the button that asks for an APK, and of the file that is chosen for it.
const APK: &str = "apk";

/// The button that downloads apksim, shown until it has been.
const APK_SETUP: &str = "apksim-setup";

/// The button that runs the newest APK the project built.
const APK_BUILT: &str = "apk-built";

/// The button that stops the app running without an emulator.
const APK_STOP: &str = "apk-stop";

/// The state of the picker.
pub struct SimulatorPanel {
  backend: Arc<dyn Backend>,
  ios: Vec<IosDevice>,
  android: Vec<String>,
  /// The Android devices that run now.
  android_running: Vec<String>,
  error: String,
  android_error: String,
  loaded: bool,
  /// The id of the row that was last opened.
  selected: String,
  /// The id of the row of the default device; empty when there is none.
  default: String,
  /// Whether an APK can be run here without an emulator.
  apk_runner: bool,
  /// The newest APK the project built.
  apk_built: Option<PathBuf>,
  /// The APK running without an emulator.
  apk_running: Option<PathBuf>,
  /// The screen that creates and configures devices and runtimes, when one is open.
  manage: Manage,
}

/// The name of a file for a label.
fn file_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

impl SimulatorPanel {
  /// A picker for the devices of `backend`.
  pub fn new(backend: Arc<dyn Backend>) -> Self {
    Self {
      backend,
      ios: Vec::new(),
      android: Vec::new(),
      android_running: Vec::new(),
      error: String::new(),
      android_error: String::new(),
      loaded: false,
      selected: String::new(),
      default: String::new(),
      apk_runner: false,
      apk_built: None,
      apk_running: None,
      manage: Manage::default(),
    }
  }

  /// Looks again at what the project built and whether an app runs.
  fn read_apk(&mut self, host: &dyn Host) {
    self.apk_running = self.backend.running_apk();
    self.apk_built = if self.apk_runner { host.project_folder().and_then(|project| self.backend.newest_apk(&project)) } else { None };
  }

  /// Runs an APK; the first run downloads apksim, which is followed in a dialog.
  fn run_apk(&mut self, path: &Path) -> Vec<Effect> {
    if self.backend.apk_needs_setup() {
      return vec![match self.backend.apk_task(Some(path)) {
        Ok(task) => Effect::Task(task),
        Err(message) => Effect::Error(message),
      }];
    }
    let result = self.backend.run_apk(path);
    self.apk_running = self.backend.running_apk();
    vec![match result {
      Ok(()) => Effect::Notify("Starting the app…".into()),
      Err(message) => Effect::Error(message),
    }]
  }

  /// Reads both platforms; a missing Android SDK must not hide the devices of the other platform.
  fn load(&mut self) {
    self.loaded = true;
    self.default = self.backend.default_device().unwrap_or_default();
    self.apk_runner = self.backend.apk_runner();
    (self.ios, self.error) = match self.backend.ios_devices() {
      Ok(devices) => (devices, String::new()),
      Err(message) => (Vec::new(), message),
    };
    (self.android, self.android_error) = match self.backend.android_devices() {
      Ok(devices) => (devices, String::new()),
      Err(message) => (Vec::new(), message),
    };
    // Without devices there is nothing to ask about.
    self.android_running = if self.android.is_empty() { Vec::new() } else { self.backend.running_android() };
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

  /// What a button of the device page does: the device is shown in the app's own window, which starts it there.
  fn show(&mut self, id: &str) -> Vec<Effect> {
    if let Some(name) = id.strip_prefix(ANDROID_PREFIX) {
      if !self.android.iter().any(|device| device == name) {
        return Vec::new();
      }
      self.selected = id.to_string();
      return vec![Effect::ShowDevice { id: id.to_string(), name: name.to_string(), detail: "This machine · Android".into() }];
    }
    match self.ios.iter().find(|device| device.id == id) {
      Some(device) => {
        self.selected = id.to_string();
        vec![Effect::ShowDevice { id: device.id.clone(), name: device.name.clone(), detail: format!("This machine · {}", device.runtime_label()) }]
      }
      None => Vec::new(),
    }
  }

  /// Makes the device of a row the default one; chosen again, there is none.
  fn toggle_default(&mut self, id: &str) -> Vec<Effect> {
    let next = (self.default != id).then_some(id);
    match self.backend.set_default_device(next) {
      Ok(()) => {
        self.default = next.unwrap_or_default().to_string();
        Vec::new()
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Turns a running device off and reads the list again, so that its row says it is stopped.
  fn stop(&mut self, id: &str) -> Vec<Effect> {
    let result = self.turn_off(id);
    self.load();
    match result {
      Ok(()) => vec![Effect::Notify("Device turned off.".into())],
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Turns a running device off and shows it again, which starts it.
  fn restart(&mut self, id: &str) -> Vec<Effect> {
    match self.turn_off(id) {
      Ok(()) => {
        self.load();
        self.show(id)
      }
      Err(message) => {
        self.load();
        vec![Effect::Error(message)]
      }
    }
  }

  /// Turns the device of a row off.
  fn turn_off(&self, id: &str) -> Result<(), String> {
    match id.strip_prefix(ANDROID_PREFIX) {
      Some(name) => self.backend.stop_android(name),
      None => self.backend.stop_ios(id),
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

  /// The heading of a platform on the page: its name with the number of devices in a pill.
  fn page_section(title: &str, count: usize, ready: bool) -> Node {
    let mut parts = vec![Node::text(title).style(TextStyle::Bold)];
    if ready {
      parts.push(Node::badge(count.to_string()));
    }
    Node::row(parts).gap(Gap::Small)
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

  /// One device of the page: its name over its system, and the icons that start or show it, turn it off and delete it.
  /// `default` marks the device the pane opens with.
  /// `stoppable` is for the devices that can be turned off from here, `deletable` for those that can be removed; `configure` are
  /// the buttons that rename or wipe it.
  #[allow(clippy::too_many_arguments)]
  fn page_row(id: &str, name: &str, detail: String, default: bool, running: bool, stoppable: bool, deletable: bool, configure: Vec<Node>) -> Node {
    let mut buttons = Vec::new();
    if running && stoppable {
      buttons
        .push(Node::button(format!("{RESTART_PREFIX}{id}")).icon("icons/rotate-ccw.svg").tooltip("Restart device").button_style(ButtonStyle::Ghost));
      buttons.push(Node::button(format!("{STOP_PREFIX}{id}")).icon("icons/power.svg").tooltip("Power off device").button_style(ButtonStyle::Ghost));
    }
    buttons.push(
      Node::button(format!("{OPEN_PREFIX}{id}"))
        // A running device is shown in this panel, not in a window of its own: the icon says that, not "opens elsewhere".
        .tooltip(if running { "Show the device in this panel" } else { "Start the device" })
        .icon(if running { "icons/panel-right-open.svg" } else { "icons/play.svg" })
        .button_style(ButtonStyle::Ghost),
    );
    // The filled star is the default device; pressing it again leaves none.
    buttons.push(
      Node::button(format!("{DEFAULT_PREFIX}{id}"))
        .icon(if default { "icons/star-fill.svg" } else { "icons/star.svg" })
        .tooltip(if default { "Remove as default device" } else { "Set as default device" })
        .button_style(ButtonStyle::Ghost),
    );
    buttons.extend(configure);
    if deletable {
      buttons.push(
        Node::button(format!("{DELETE_PREFIX}{id}")).icon("icons/trash.svg").tooltip("Delete the device").button_style(ButtonStyle::Ghost).ask(
          format!("Delete {name}?"),
          DELETE_WARNING,
          "Delete",
        ),
      );
    }
    let detail = Node::text(detail).style(TextStyle::Small).tone(if running { Tone::Success } else { Tone::Muted });
    Node::row([Node::column([Node::text(name).style(TextStyle::Bold), detail]).gap(Gap::None), Node::row(buttons).gap(Gap::Small)]).between()
  }

  /// The row that runs one APK without any virtual device; until apksim is there, it also offers to fetch it.
  fn apk_row(needs_setup: bool, built: Option<&Path>, running: Option<&Path>) -> Node {
    let mut buttons = Vec::new();
    if running.is_some() {
      buttons.push(Node::button(APK_STOP).label("Stop").tooltip("Stop the running app").button_style(ButtonStyle::Outline));
    }
    if let Some(built) = built {
      buttons.push(
        Node::button(APK_BUILT)
          .label(format!("Run {}", file_name(built)))
          .tooltip("The newest APK the project built")
          .button_style(ButtonStyle::Outline),
      );
    }
    if needs_setup {
      buttons.push(
        Node::button(APK_SETUP)
          .label("Set up")
          .tooltip("Download apksim (about 600 MB) and follow it step by step")
          .button_style(ButtonStyle::Outline),
      );
    }
    buttons.push(Node::button(APK).label("Choose APK…").tooltip("Experimental: runs one app without an emulator").button_style(ButtonStyle::Outline));
    Node::row([
      Node::column([
        Node::text("Run an APK").style(TextStyle::Bold),
        match running {
          Some(apk) => Node::text(format!("Running {}", file_name(apk))).style(TextStyle::Small).tone(Tone::Success),
          None => Node::text("No emulator · apksim").style(TextStyle::Small).tone(Tone::Muted),
        },
      ])
      .gap(Gap::None),
      Node::row(buttons).gap(Gap::Small),
    ])
    .between()
  }

  /// The row that installs the device of the newest Android the setup knows, until there is one.
  fn api_row() -> Node {
    Node::row([
      Node::column([
        Node::text(setup::DEVICE_NAME).style(TextStyle::Bold),
        Node::text("Android 16 · not installed").style(TextStyle::Small).tone(Tone::Muted),
      ])
      .gap(Gap::None),
      Node::button("android-setup").label("Install").tooltip("Downloads the API 36 system image").button_style(ButtonStyle::Outline),
    ])
    .between()
  }

  /// The page of the main area: a title with the way to read the devices again, then each platform's devices in a card.
  fn page(&self) -> Node {
    let (ios_tool, avd_tool) = (self.backend.simctl().is_some(), self.backend.avd_manager().is_some());
    let mut actions = Vec::new();
    if ios_tool || avd_tool {
      actions.extend(manage::page_buttons());
    }
    actions.push(Node::button("refresh").icon("icons/rotate-cw.svg").tooltip("Refresh devices").button_style(ButtonStyle::Ghost));
    let mut sections: Vec<Node> = vec![Node::row([Node::text("Devices").style(TextStyle::Title), Node::row(actions).gap(Gap::Small)]).between()];
    let can_delete = cfg!(target_os = "macos");
    sections.push(Self::page_group(
      Self::page_section("iOS Simulators", self.ios.len(), self.loaded && self.error.is_empty()),
      if !self.error.is_empty() {
        vec![Self::status("iOS Simulator unavailable", &self.error, false)]
      } else if !self.loaded {
        vec![Node::spinner("Loading devices…")]
      } else {
        // The running devices come first: they are the ones to go back to.
        let mut ios: Vec<_> = self.ios.iter().collect();
        ios.sort_by_key(|device| (device.state != "Booted", device.id != self.default));
        ios
          .into_iter()
          .map(|device| {
            let running = device.state == "Booted";
            let detail = if running { format!("Running · {}", device.runtime_label()) } else { device.runtime_label() };
            // A running device is turned off first.
            let deletable = can_delete && !running && ios::is_device_id(&device.id);
            let configure = if ios_tool { manage::row_buttons(&device.id, &device.name, true, !running) } else { Vec::new() };
            Self::page_row(&device.id, &device.name, detail, device.id == self.default, running, true, deletable, configure)
          })
          .collect()
      },
    ));
    let mut android: Vec<Node> = Vec::new();
    if self.apk_runner {
      android.push(Self::apk_row(self.backend.apk_needs_setup(), self.apk_built.as_deref(), self.apk_running.as_deref()));
    }
    if !self.android_error.is_empty() {
      android.push(Self::status("Android Emulator unavailable", &self.android_error, true));
    } else if !self.loaded {
      android.push(Node::spinner("Loading devices…"));
    } else {
      if !self.android.iter().any(|name| name == setup::DEVICE_NAME) {
        android.push(Self::api_row());
      }
      // The default device leads its platform.
      let mut names: Vec<_> = self.android.iter().collect();
      names.sort_by_key(|name| self.default.strip_prefix(ANDROID_PREFIX) != Some(name.as_str()));
      android.extend(names.into_iter().map(|name| {
        let running = self.android_running.contains(name);
        let detail = if running { "Running · Virtual device" } else { "Virtual device" };
        // A running device is turned off before it can be renamed, wiped or deleted.
        let id = format!("{ANDROID_PREFIX}{name}");
        let configure = if avd_tool { manage::row_buttons(&id, name, !running, !running) } else { Vec::new() };
        Self::page_row(&id, name, detail.into(), id == self.default, running, true, !running, configure)
      }));
    }
    sections.push(Self::page_group(Self::page_section("Android", self.android.len(), self.loaded && self.android_error.is_empty()), android));
    Node::scroll("device-page", [Node::column(sections).gap(Gap::Large).pad()])
  }

  /// A platform's heading over its devices: a card of rows, or what stands in their place (a message, a spinner).
  fn page_group(heading: Node, rows: Vec<Node>) -> Node {
    Node::column([heading, Node::card(rows)]).gap(Gap::Small)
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

/// What deleting a device takes with it.
const DELETE_WARNING: &str = "This permanently deletes the virtual device and its data, including installed apps and snapshots.";

/// The context menu action that deletes a device, after the user confirms it.
fn delete_action(name: &str) -> ItemAction {
  ItemAction::new("delete", "Delete Device…").icon("icons/trash.svg").confirm(format!("Delete {name}?"), DELETE_WARNING, "Delete")
}

impl Panel for SimulatorPanel {
  /// Refreshes the devices on entry and boots a device only after the user selects it.
  fn update(&mut self, event: &Event, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    // Creating and configuring has screens and events of its own; a change there is read into the list again.
    if let Some(outcome) = self.manage.update(event, fields, self.backend.as_ref()) {
      if outcome.changed {
        self.load();
      }
      return outcome.effects;
    }
    match event {
      Event::Init => {
        self.load();
        self.read_apk(host);
        // A job such as a download has ended: the open screen reads again.
        return self.manage.reread();
      }
      Event::Click(id) if id == "refresh" => {
        self.load();
        self.read_apk(host);
      }
      // A build may have finished, or the app may have been closed.
      Event::Refresh => self.read_apk(host),
      Event::Click(id) if id == APK_BUILT => {
        // Looked up again, so that the file built last is the one that runs.
        self.read_apk(host);
        return match self.apk_built.clone() {
          Some(apk) => self.run_apk(&apk),
          None => vec![Effect::Error("The project has no built APK any more.".into())],
        };
      }
      Event::Click(id) if id == APK_STOP => {
        let result = self.backend.stop_apk();
        self.apk_running = self.backend.running_apk();
        return vec![match result {
          Ok(()) => Effect::Notify("The app was stopped.".into()),
          Err(message) => Effect::Error(message),
        }];
      }
      Event::Click(id) if id == "android-setup" => match self.backend.android_setup() {
        Ok(task) => return vec![Effect::Task(task)],
        Err(message) => self.android_error = message,
      },
      Event::Select(id) => self.open(id),
      // The device page's buttons: "open:<row id>" starts the device the row names, as choosing it in the sidebar does.
      Event::Click(id) if id.starts_with(OPEN_PREFIX) => return self.show(&id[OPEN_PREFIX.len()..]),
      Event::Click(id) if id.starts_with(DEFAULT_PREFIX) => return self.toggle_default(&id[DEFAULT_PREFIX.len()..]),
      // A default device that is gone shows nothing, and the list stays.
      Event::Click(id) if id == OPEN_DEFAULT => {
        if !self.loaded {
          self.load();
        }
        return self.show(&self.default.clone());
      }
      Event::Click(id) if id.starts_with(STOP_PREFIX) => return self.stop(&id[STOP_PREFIX.len()..]),
      Event::Click(id) if id.starts_with(RESTART_PREFIX) => return self.restart(&id[RESTART_PREFIX.len()..]),
      Event::Menu { item, action } if action == "delete" => return self.delete(item),
      Event::Click(id) if id.starts_with(DELETE_PREFIX) => return self.delete(&id[DELETE_PREFIX.len()..]),
      Event::Click(id) if id == APK => return vec![Effect::PickFile { id: APK.into(), prompt: "Run".into() }],
      Event::Click(id) if id == APK_SETUP => {
        return vec![match self.backend.apk_task(None) {
          Ok(task) => Effect::Task(task),
          Err(message) => Effect::Error(message),
        }]
      }
      Event::File { id, path } if id == APK => return self.run_apk(path),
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
          Node::button("refresh").icon("icons/rotate-cw.svg").tooltip("Refresh devices").button_style(ButtonStyle::Ghost),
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
    .page(Some(self.manage.page().unwrap_or_else(|| self.page())))
  }

  /// The row the work concerns: for a button of the device page, the button itself, which the window finds its row by.
  fn pending_row(&self, event: &Event) -> Option<String> {
    match event {
      Event::Click(id) if [OPEN_PREFIX, STOP_PREFIX, RESTART_PREFIX, DELETE_PREFIX].iter().any(|prefix| id.starts_with(prefix)) => Some(id.clone()),
      Event::Click(id) if manage::pending(id).is_some() => Some(id.clone()),
      Event::Select(id) | Event::Menu { item: id, .. } => Some(id.clone()),
      _ => None,
    }
  }

  /// Shows what is happening on the row of a device: its emulator booting, a simulator opening, or the device being deleted.
  fn pending(&self, event: &Event) -> Option<&'static str> {
    match event {
      Event::Click(id) if manage::pending(id).is_some() => manage::pending(id),
      // Choosing a system or a device type is instant.
      Event::Select(id) if manage::is_choice(id) => None,
      Event::Select(id) if id.starts_with(ANDROID_PREFIX) => Some("Starting…"),
      Event::Click(id) if id.starts_with(OPEN_PREFIX) => Some("Opening…"),
      Event::Click(id) if id.starts_with(STOP_PREFIX) => Some("Turning off…"),
      Event::Click(id) if id.starts_with(RESTART_PREFIX) => Some("Restarting…"),
      Event::Click(id) if id.starts_with(DELETE_PREFIX) => Some("Deleting…"),
      Event::Select(_) => Some("Opening…"),
      Event::Menu { action, .. } if action == "delete" => Some("Deleting…"),
      _ => None,
    }
  }
}
