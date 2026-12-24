//! The screens of the device page that create and configure devices and manage runtimes and system images, and the downloads
//! they start. The work itself is in `ws-devices`; only what is in a list that was just read is created from or removed.

use crate::{android, setup, Backend};
use std::{path::PathBuf, process::Command, time::Duration};
use ws_devices::{AvdManager, Runtime, RuntimeImage, SystemImage};
use ws_extensions::{ButtonStyle, Effect, Event, Fields, Gap, Node, Task, TaskIo, TextStyle, Tone};

/// The id of the field with the name of a new or renamed device.
const NAME: &str = "device-name";

/// The id of the field with the iOS version to download.
const VERSION: &str = "runtime-version";

/// The prefix of an Android row's id.
const ANDROID: &str = "android:";

/// The prefixes of the ids of the buttons and rows of these screens.
const RENAME: &str = "rename:";
const WIPE: &str = "wipe:";
const SYSTEM: &str = "system:";
const KIND: &str = "type:";
const DROP_RUNTIME: &str = "drop-runtime:";
const DROP_IMAGE: &str = "drop-image:";
const GET_IMAGE: &str = "get-image:";

/// The form of a new device.
#[derive(Default)]
struct New {
  android: bool,
  loaded: bool,
  error: String,
  runtimes: Vec<Runtime>,
  images: Vec<SystemImage>,
  profiles: Vec<String>,
  /// The chosen runtime or system image.
  system: String,
  /// The chosen device type.
  kind: String,
}

/// What the screen of runtimes and system images shows.
#[derive(Default)]
struct Library {
  loaded: bool,
  runtimes: Vec<RuntimeImage>,
  images: Vec<SystemImage>,
  ios_error: String,
  android_error: String,
}

/// Which screen stands in the place of the device list.
#[derive(Default)]
enum Screen {
  #[default]
  Devices,
  New(New),
  Rename {
    id: String,
    name: String,
  },
  Library(Library),
}

/// What an event did here.
pub(crate) struct Outcome {
  pub effects: Vec<Effect>,
  /// Whether the devices changed, so that the list is read again.
  pub changed: bool,
}

/// The state of the screens.
#[derive(Default)]
pub(crate) struct Manage {
  screen: Screen,
}

/// The buttons of the page's heading that open the screens.
pub(crate) fn page_buttons() -> [Node; 2] {
  [
    Node::button("manage:new").label("New device").button_style(ButtonStyle::Outline),
    Node::button("manage:library").label("Runtimes").tooltip("Runtimes and system images").button_style(ButtonStyle::Ghost),
  ]
}

/// The buttons of a device's row that rename and wipe it, each when the device's state allows it.
pub(crate) fn row_buttons(id: &str, name: &str, rename: bool, wipe: bool) -> Vec<Node> {
  let mut buttons = Vec::new();
  if rename {
    buttons.push(Node::button(format!("{RENAME}{id}")).icon("icons/pencil.svg").tooltip("Rename device").button_style(ButtonStyle::Ghost));
  }
  if wipe {
    buttons.push(Node::button(format!("{WIPE}{id}")).icon("icons/undo-2.svg").tooltip("Wipe the device").button_style(ButtonStyle::Ghost).ask(
      format!("Wipe {name}?"),
      "This erases installed apps, settings, data and snapshots. The device itself is kept.",
      "Wipe",
    ));
  }
  buttons
}

/// The text a button's row shows while its work runs; `None` for other buttons.
pub(crate) fn pending(id: &str) -> Option<&'static str> {
  match id {
    "manage:create" => Some("Creating…"),
    "manage:rename" => Some("Renaming…"),
    _ if id.starts_with(WIPE) => Some("Wiping…"),
    _ if id.starts_with(DROP_RUNTIME) || id.starts_with(DROP_IMAGE) => Some("Removing…"),
    _ => None,
  }
}

/// Whether a row is a choice of the form of a new device.
pub(crate) fn is_choice(id: &str) -> bool {
  id.starts_with(SYSTEM) || id.starts_with(KIND)
}

/// An outcome that changed no device.
fn quiet(effects: Vec<Effect>) -> Option<Outcome> {
  Some(Outcome { effects, changed: false })
}

/// Opens a screen: it is drawn with a spinner first, and read by the event that follows.
fn load_next() -> Vec<Effect> {
  vec![Effect::Queue(Event::Load)]
}

/// Erases the device of a row.
fn wipe(id: &str, backend: &dyn Backend) -> Result<(), String> {
  match id.strip_prefix(ANDROID) {
    Some(name) => backend.avd_manager().ok_or("Could not locate the Android SDK.")?.wipe(name),
    None => backend.simctl().ok_or("iOS simulators need macOS and Xcode.")?.erase(id),
  }
}

impl Manage {
  /// Asks an open screen that shows lists to read them again.
  pub(crate) fn reread(&self) -> Vec<Effect> {
    match self.screen {
      Screen::New(_) | Screen::Library(_) => load_next(),
      Screen::Devices | Screen::Rename { .. } => Vec::new(),
    }
  }

  /// Handles an event of these screens; `None` for any other.
  pub(crate) fn update(&mut self, event: &Event, fields: &Fields, backend: &dyn Backend) -> Option<Outcome> {
    match event {
      Event::Load => {
        self.load(backend);
        quiet(Vec::new())
      }
      Event::Tab { id, value } if id == "platform" => {
        self.screen = Screen::New(New { android: value == "android", ..New::default() });
        quiet(load_next())
      }
      Event::Select(id) if is_choice(id) => {
        self.choose(id);
        quiet(Vec::new())
      }
      Event::Click(id) => self.click(id, fields, backend),
      _ => None,
    }
  }

  /// What a button of the screens does.
  fn click(&mut self, id: &str, fields: &Fields, backend: &dyn Backend) -> Option<Outcome> {
    match id {
      "manage:new" => {
        // The platform that can be managed here is shown first.
        self.screen = Screen::New(New { android: backend.simctl().is_none(), ..New::default() });
        quiet(load_next())
      }
      "manage:library" => {
        self.screen = Screen::Library(Library::default());
        quiet(load_next())
      }
      "manage:back" => {
        self.screen = Screen::Devices;
        Some(Outcome { effects: Vec::new(), changed: true })
      }
      "manage:create" => {
        let result = self.create(fields.get(NAME).trim(), backend);
        Some(self.finish(result, "Device created."))
      }
      "manage:rename" => {
        let result = self.rename(fields.get(NAME).trim(), backend);
        Some(self.finish(result, "Device renamed."))
      }
      "manage:get-runtime" => quiet(vec![match ws_devices::runtime_download_arguments(fields.get(VERSION)) {
        Ok(arguments) => Effect::Task(std::sync::Arc::new(DownloadRuntime { arguments })),
        Err(message) => Effect::Error(message),
      }]),
      _ if id.starts_with(RENAME) => {
        let id = id[RENAME.len()..].to_owned();
        // A simulator's row only has its identifier; its name is read from the list.
        let name = match id.strip_prefix(ANDROID) {
          Some(name) => name.to_owned(),
          None => backend.ios_devices().unwrap_or_default().into_iter().find(|device| device.id == id).map(|device| device.name).unwrap_or_default(),
        };
        self.screen = Screen::Rename { id, name };
        quiet(Vec::new())
      }
      _ if id.starts_with(WIPE) => {
        let result = wipe(&id[WIPE.len()..], backend);
        Some(self.finish(result, "Device wiped."))
      }
      _ if id.starts_with(DROP_RUNTIME) || id.starts_with(DROP_IMAGE) => quiet(self.remove(id, backend)),
      _ if id.starts_with(GET_IMAGE) => quiet(self.download_image(&id[GET_IMAGE.len()..], backend)),
      _ => None,
    }
  }

  /// Goes back to the list after a change that worked, and says how it went.
  fn finish(&mut self, result: Result<(), String>, done: &str) -> Outcome {
    match result {
      Ok(()) => {
        self.screen = Screen::Devices;
        Outcome { effects: vec![Effect::Notify(done.into())], changed: true }
      }
      // The form stays, so that what was typed can be corrected.
      Err(message) => Outcome { effects: vec![Effect::Error(message)], changed: false },
    }
  }

  /// Reads what the open screen shows.
  fn load(&mut self, backend: &dyn Backend) {
    match &mut self.screen {
      Screen::New(form) if form.android => {
        form.loaded = true;
        let Some(manager) = backend.avd_manager() else {
          form.error = "The Android SDK was not found. Set up the Android Emulator first.".into();
          return;
        };
        form.images = manager.installed_images();
        match manager.profiles() {
          Ok(profiles) => form.profiles = profiles,
          Err(message) => form.error = message,
        }
      }
      Screen::New(form) => {
        form.loaded = true;
        match backend.simctl().ok_or_else(|| "iOS simulators need macOS and Xcode.".to_owned()).and_then(|tool| tool.runtimes()) {
          Ok(runtimes) => form.runtimes = runtimes,
          Err(message) => form.error = message,
        }
      }
      Screen::Library(library) => {
        library.loaded = true;
        if let Some(tool) = backend.simctl() {
          match tool.runtime_images() {
            Ok(runtimes) => (library.runtimes, library.ios_error) = (runtimes, String::new()),
            Err(message) => library.ios_error = message,
          }
        }
        if let Some(manager) = backend.avd_manager() {
          // Without the list from Google the installed images are still shown.
          match manager.images() {
            Ok(images) => (library.images, library.android_error) = (images, String::new()),
            Err(message) => (library.images, library.android_error) = (manager.installed_images(), message),
          }
        }
      }
      Screen::Devices | Screen::Rename { .. } => {}
    }
  }

  /// Takes a chosen runtime, system image or device type, only when the list has it.
  fn choose(&mut self, id: &str) {
    let Screen::New(form) = &mut self.screen else { return };
    if let Some(system) = id.strip_prefix(SYSTEM) {
      form.system = system.to_owned();
      // A device type of another runtime may not run on this one.
      if !form.android && !form.runtimes.iter().any(|runtime| runtime.id == system && runtime.device_types.iter().any(|kind| kind.id == form.kind)) {
        form.kind.clear();
      }
    } else if let Some(kind) = id.strip_prefix(KIND) {
      form.kind = kind.to_owned();
    }
  }

  /// Makes the device of the form.
  fn create(&self, name: &str, backend: &dyn Backend) -> Result<(), String> {
    let Screen::New(form) = &self.screen else { return Err("Open the form of a new device first.".into()) };
    if name.is_empty() {
      return Err("Enter a name for the device.".into());
    }
    if form.android {
      let manager = backend.avd_manager().ok_or("Could not locate the Android SDK.")?;
      if !form.images.iter().any(|image| image.package == form.system) || !form.profiles.contains(&form.kind) {
        return Err("Choose a system image and a device type.".into());
      }
      manager.create(name, &form.system, &form.kind)?;
      // The emulator's Back, Home and Overview buttons need the virtual keyboard; a device without it still works.
      if let Some(home) = android::avd_home() {
        let _ = android::enable_keyboard(&home, name);
      }
    } else {
      let tool = backend.simctl().ok_or("iOS simulators need macOS and Xcode.")?;
      let runtime = form.runtimes.iter().find(|runtime| runtime.id == form.system).ok_or("Choose a runtime and a device type.")?;
      if !runtime.device_types.iter().any(|kind| kind.id == form.kind) {
        return Err("Choose a device type of this runtime.".into());
      }
      tool.create(name, &form.kind, &form.system)?;
    }
    Ok(())
  }

  /// Gives the device of the rename screen its new name.
  fn rename(&self, new_name: &str, backend: &dyn Backend) -> Result<(), String> {
    let Screen::Rename { id, name } = &self.screen else { return Err("Choose a device to rename first.".into()) };
    if new_name == name {
      return Ok(());
    }
    match id.strip_prefix(ANDROID) {
      Some(name) => backend.avd_manager().ok_or("Could not locate the Android SDK.")?.rename(name, new_name),
      None => backend.simctl().ok_or("iOS simulators need macOS and Xcode.")?.rename(id, new_name),
    }
  }

  /// Removes a runtime or a system image of the list, and reads the list again.
  fn remove(&mut self, id: &str, backend: &dyn Backend) -> Vec<Effect> {
    let Screen::Library(library) = &mut self.screen else { return Vec::new() };
    let result = if let Some(runtime) = id.strip_prefix(DROP_RUNTIME) {
      match backend.simctl().filter(|_| library.runtimes.iter().any(|image| image.id == runtime && image.deletable)) {
        Some(tool) => tool.delete_runtime(runtime),
        None => Err("This runtime cannot be removed.".into()),
      }
    } else {
      let package = &id[DROP_IMAGE.len()..];
      match backend.avd_manager().filter(|_| library.images.iter().any(|image| image.package == package && image.installed)) {
        Some(manager) => manager.delete_image(package),
        None => Err("This system image cannot be removed.".into()),
      }
    };
    library.loaded = false;
    let mut effects = load_next();
    effects.push(match result {
      Ok(()) => Effect::Notify("Removed.".into()),
      Err(message) => Effect::Error(message),
    });
    effects
  }

  /// Starts the download of an offered system image, in a dialog.
  fn download_image(&self, package: &str, backend: &dyn Backend) -> Vec<Effect> {
    let Screen::Library(library) = &self.screen else { return Vec::new() };
    let offered = library.images.iter().any(|image| image.package == package && !image.installed);
    match backend.avd_manager().filter(|_| offered) {
      Some(manager) => vec![Effect::Task(std::sync::Arc::new(DownloadImage { manager, package: package.to_owned() }))],
      None => vec![Effect::Error("This system image is not offered. Refresh the list.".into())],
    }
  }

  /// The page of the open screen; `None` while the device list is shown.
  pub(crate) fn page(&self) -> Option<Node> {
    let (title, content) = match &self.screen {
      Screen::Devices => return None,
      Screen::New(form) => ("New device", new_form(form)),
      Screen::Rename { name, .. } => (
        "Rename device",
        vec![
          Node::input(NAME).value(name.clone()).placeholder("Name"),
          Node::row([Node::button("manage:rename").label("Rename").button_style(ButtonStyle::Primary)]),
        ],
      ),
      Screen::Library(library) => ("Runtimes and system images", library_rows(library)),
    };
    let header =
      Node::row([Node::text(title).style(TextStyle::Title), Node::button("manage:back").label("Back").button_style(ButtonStyle::Ghost)]).between();
    Some(Node::scroll("device-manage", [Node::column(std::iter::once(header).chain(content)).pad()]))
  }
}

/// A row that can be chosen in the form of a new device.
fn choice(id: String, title: String, chosen: bool) -> Node {
  Node::item(id, title).selected(chosen)
}

/// The form of a new device: the platform, the name, then what it runs and what it is.
fn new_form(form: &New) -> Vec<Node> {
  let mut content = vec![Node::tabs("platform", [("ios", "iOS"), ("android", "Android")], if form.android { "android" } else { "ios" })];
  if !form.loaded {
    content.push(Node::spinner("Reading what is installed…"));
    return content;
  }
  if !form.error.is_empty() {
    content.push(Node::text(form.error.clone()).tone(Tone::Danger));
    return content;
  }
  let placeholder = if form.android { "Name (letters, digits, dots, dashes, underscores)" } else { "Name" };
  content.push(Node::input(NAME).placeholder(placeholder));
  content.push(Node::row([Node::button("manage:create").label("Create device").button_style(ButtonStyle::Primary)]));
  let (systems, kinds): (Vec<Node>, Vec<Node>) = if form.android {
    (
      form.images.iter().map(|image| choice(format!("{SYSTEM}{}", image.package), image.label(), image.package == form.system)).collect(),
      form.profiles.iter().map(|profile| choice(format!("{KIND}{profile}"), profile.clone(), *profile == form.kind)).collect(),
    )
  } else {
    let kinds = form.runtimes.iter().find(|runtime| runtime.id == form.system).map(|runtime| runtime.device_types.as_slice()).unwrap_or_default();
    (
      form.runtimes.iter().map(|runtime| choice(format!("{SYSTEM}{}", runtime.id), runtime.name.clone(), runtime.id == form.system)).collect(),
      kinds.iter().map(|kind| choice(format!("{KIND}{}", kind.id), kind.name.clone(), kind.id == form.kind)).collect(),
    )
  };
  content.push(Node::heading(if form.android { "System image" } else { "Runtime" }, ""));
  content.push(if systems.is_empty() {
    Node::text("Nothing is installed. Download one under Runtimes.").tone(Tone::Muted)
  } else {
    Node::list(systems)
  });
  content.push(Node::heading("Device type", ""));
  content.push(if kinds.is_empty() { Node::text("Choose a runtime first.").tone(Tone::Muted) } else { Node::list(kinds) });
  content
}

/// One runtime or system image: its name over its state, and what can be done with it.
fn library_row(name: String, detail: String, button: Option<Node>) -> Node {
  let words = Node::column([Node::text(name).style(TextStyle::Bold), Node::text(detail).style(TextStyle::Small).tone(Tone::Muted)]).gap(Gap::None);
  Node::row(std::iter::once(words).chain(button)).between()
}

/// The installed iOS runtimes with the way to download one, and the Android system images, installed and offered.
fn library_rows(library: &Library) -> Vec<Node> {
  if !library.loaded {
    return vec![Node::spinner("Reading runtimes and system images…")];
  }
  let mut ios: Vec<Node> = library
    .runtimes
    .iter()
    .map(|runtime| {
      let button = runtime.deletable.then(|| {
        Node::button(format!("{DROP_RUNTIME}{}", runtime.id))
          .icon("icons/trash.svg")
          .tooltip("Remove the runtime")
          .button_style(ButtonStyle::Ghost)
          .ask(format!("Remove {}?", runtime.name), "Simulators that use this runtime stop working until it is downloaded again.", "Remove")
      });
      library_row(runtime.name.clone(), format!("Installed · {:.1} GB", runtime.size as f64 / 1e9), button)
    })
    .collect();
  if !library.ios_error.is_empty() {
    ios.push(Node::text(library.ios_error.clone()).tone(Tone::Danger));
  }
  ios.push(Node::input(VERSION).placeholder("iOS version or build (empty for the newest)"));
  ios.push(Node::row([Node::button("manage:get-runtime").label("Download iOS runtime").button_style(ButtonStyle::Outline)]));
  let mut content = vec![Node::heading("iOS runtimes", ""), Node::card(ios), Node::heading("Android system images", "")];
  let mut images: Vec<&SystemImage> = library.images.iter().collect();
  images.sort_by_key(|image| !image.installed);
  let mut rows: Vec<Node> = images
    .into_iter()
    .map(|image| {
      let package = &image.package;
      let button = if image.installed {
        Node::button(format!("{DROP_IMAGE}{package}")).icon("icons/trash.svg").tooltip("Remove the image").button_style(ButtonStyle::Ghost).ask(
          format!("Remove {}?", image.label()),
          "It has to be downloaded again before a device can use it.",
          "Remove",
        )
      } else {
        Node::button(format!("{GET_IMAGE}{package}")).icon("icons/download.svg").tooltip("Download the image").button_style(ButtonStyle::Ghost)
      };
      library_row(image.label(), if image.installed { "Installed".into() } else { "Available".into() }, Some(button))
    })
    .collect();
  if !library.android_error.is_empty() {
    rows.push(Node::text(library.android_error.clone()).tone(Tone::Danger));
  }
  if rows.is_empty() {
    rows.push(Node::text("No system images. Set up the Android Emulator first.").tone(Tone::Muted));
  }
  content.push(Node::card(rows));
  content
}

/// The dialog job that downloads an Android system image, after the SDK's licenses are agreed to.
struct DownloadImage {
  manager: AvdManager,
  package: String,
}

impl Task for DownloadImage {
  /// The title of the dialog.
  fn title(&self) -> String {
    "Download system image".into()
  }

  /// What is downloaded.
  fn intro(&self) -> String {
    format!("This downloads {} from Google (usually more than 1 GB). Any license not accepted yet is shown first.", self.package)
  }

  /// Google's terms, which the user may read first.
  fn terms(&self) -> Option<(String, String)> {
    Some(("Read Google’s Android SDK terms".into(), "https://developer.android.com/studio/terms".into()))
  }

  /// Accepts the licenses with the user, then installs the package.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    ws_devices::check_image(&self.package)?;
    let root: PathBuf = self.manager.root().to_path_buf();
    let tools = root.join("cmdline-tools/latest/bin");
    let java = root.join(".runtime/temurin-21/Contents/Home");
    let sdk = setup::Sdk {
      java_home: java.join("bin/java").is_file().then_some(java),
      manager: tools.join("sdkmanager"),
      avd: tools.join("avdmanager"),
      root,
    };
    setup::accept_licenses(&sdk, io)?;
    io.progress(None, "Downloading the system image…");
    let mut command = sdk.command(&sdk.manager);
    command.arg(format!("--sdk_root={}", sdk.root.display())).args(["--install", &self.package]);
    if sdk.run(&mut command, None, io)?.0 {
      Ok(())
    } else {
      Err("The system image was not installed.".into())
    }
  }
}

/// Passes on what `xcodebuild` says, turning its percentages into progress.
struct Percentages<'a>(&'a mut dyn TaskIo);

impl TaskIo for Percentages<'_> {
  /// A line with a percentage moves the progress bar; any other goes to the details.
  fn log(&mut self, line: &str) {
    match ws_devices::download_percent(line) {
      Some(percent) => self.0.progress(Some(percent), line),
      None => self.0.log(line),
    }
  }

  fn progress(&mut self, percent: Option<f32>, step: &str) {
    self.0.progress(percent, step);
  }

  fn review(&mut self, prompt: &str, text: &str) -> bool {
    self.0.review(prompt, text)
  }

  fn cancelled(&self) -> bool {
    self.0.cancelled()
  }
}

/// What to do when Xcode's license was not agreed to; agreeing needs an administrator, so the app cannot do it.
const XCODE_LICENSE: &str = "Accept Xcode’s license first: open Xcode, or run `sudo xcodebuild -license` in a terminal. Then try again.";

/// The dialog job that downloads an iOS runtime through Xcode.
struct DownloadRuntime {
  /// The arguments of `xcodebuild`.
  arguments: Vec<String>,
}

impl Task for DownloadRuntime {
  /// The title of the dialog.
  fn title(&self) -> String {
    "Download iOS runtime".into()
  }

  /// What is downloaded.
  fn intro(&self) -> String {
    "Xcode downloads the iOS Simulator runtime from Apple (several GB), under the Xcode license you accepted.".into()
  }

  /// Apple's terms, which the user may read first.
  fn terms(&self) -> Option<(String, String)> {
    Some(("Read the Xcode license".into(), "https://www.apple.com/legal/sla/docs/xcode.pdf".into()))
  }

  /// Checks the license, then downloads.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    let check = ws_process::Invocation::new("xcodebuild").args(["-license", "check"]).timeout(Duration::from_secs(30));
    let agreed = ws_process::run(&check, None).map_err(|failure| format!("Could not run Xcode: {}", failure.detail()))?;
    if !agreed.success {
      return Err(XCODE_LICENSE.into());
    }
    io.progress(None, "Downloading the runtime…");
    let (done, transcript) = setup::run_command(Command::new("xcodebuild").args(&self.arguments), None, &mut Percentages(io))?;
    if done {
      Ok(())
    } else {
      Err(format!("The runtime was not downloaded. {}", transcript.lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default()))
    }
  }
}
