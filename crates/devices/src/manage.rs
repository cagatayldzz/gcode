//! Creating and configuring devices and managing what they run on: iOS runtimes through `simctl` and `xcodebuild`, Android
//! virtual devices and system images through the SDK's `avdmanager` and `sdkmanager`. Everything here blocks, so it is called off
//! the interface thread.

use super::{android::check_name, check_id, run::within, Simctl, LONG, SHORT};
use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
  time::Duration,
};

/// How long the SDK's manager may take to list every package, which it reads over the network.
const LISTING: Duration = Duration::from_secs(120);

/// A kind of device a runtime can run, such as an iPhone model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceType {
  /// The identifier `simctl` takes.
  pub id: String,
  pub name: String,
}

/// An iOS runtime that devices can be made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
  /// The identifier `simctl create` takes.
  pub id: String,
  pub name: String,
  /// The iPhones and iPads this runtime runs.
  pub device_types: Vec<DeviceType>,
}

/// An installed iOS runtime as a disk image, which is what can be removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeImage {
  /// The identifier of the disk image.
  pub id: String,
  pub name: String,
  /// The space it takes, in bytes.
  pub size: u64,
  pub deletable: bool,
}

/// An Android system image, installed or offered by the SDK.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemImage {
  /// The package name, such as `system-images;android-36;google_apis;arm64-v8a`.
  pub package: String,
  pub installed: bool,
}

impl SystemImage {
  /// The image as people read it: `Android API 36 · google_apis`.
  pub fn label(&self) -> String {
    let mut parts = self.package.split(';').skip(1);
    let api = parts.next().unwrap_or_default().trim_start_matches("android-");
    let tag = parts.next().unwrap_or_default();
    format!("Android API {api} · {tag}")
  }
}

/// A name of a simulator: any text that cannot be read as an option.
fn check_simulator_name(name: &str) -> Result<(), String> {
  if !name.trim().is_empty() && !name.starts_with('-') && !name.chars().any(char::is_control) {
    Ok(())
  } else {
    Err("Enter a name for the device that does not start with a dash.".into())
  }
}

/// An identifier of a runtime or device type, as Apple writes them.
fn check_identifier(id: &str) -> Result<(), String> {
  if id.starts_with("com.apple.CoreSimulator.") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
    Ok(())
  } else {
    Err("This is not the identifier of a simulator runtime or device type.".into())
  }
}

/// The JSON a `simctl` listing printed.
fn json(text: &str) -> Result<serde_json::Value, String> {
  serde_json::from_str(text).map_err(|error| format!("Could not read the simulator list: {error}"))
}

/// The text of a field of a JSON object.
fn field(value: &serde_json::Value, key: &str) -> Option<String> {
  value.get(key).and_then(serde_json::Value::as_str).map(str::to_owned)
}

impl Simctl {
  /// The installed iOS runtimes that are usable, newest first, each with the iPhones and iPads it runs.
  pub fn runtimes(&self) -> Result<Vec<Runtime>, String> {
    let listing = json(&self.run(&["list", "runtimes", "-j"], SHORT, "Could not list the runtimes")?)?;
    let mut runtimes: Vec<Runtime> = listing["runtimes"]
      .as_array()
      .into_iter()
      .flatten()
      .filter(|runtime| runtime["isAvailable"].as_bool() == Some(true))
      .filter_map(|runtime| {
        let id = field(runtime, "identifier").filter(|id| id.contains(".SimRuntime.iOS-"))?;
        let device_types = runtime["supportedDeviceTypes"]
          .as_array()
          .into_iter()
          .flatten()
          .filter(|kind| matches!(kind["productFamily"].as_str(), Some("iPhone" | "iPad")))
          .filter_map(|kind| Some(DeviceType { id: field(kind, "identifier")?, name: field(kind, "name")? }))
          .collect();
        Some(Runtime { name: field(runtime, "name")?, id, device_types })
      })
      .collect();
    runtimes.reverse();
    Ok(runtimes)
  }

  /// The runtime disk images on this computer, with the space each takes.
  pub fn runtime_images(&self) -> Result<Vec<RuntimeImage>, String> {
    let listing = json(&self.run(&["runtime", "list", "-j"], SHORT, "Could not list the runtime images")?)?;
    let mut images: Vec<RuntimeImage> = listing
      .as_object()
      .into_iter()
      .flatten()
      .filter_map(|(id, image)| {
        let runtime = field(image, "runtimeIdentifier")?;
        let platform = runtime.rsplit('.').next()?.split('-').next()?.to_owned();
        let version = field(image, "version")?;
        let name = match field(image, "build") {
          Some(build) => format!("{platform} {version} ({build})"),
          None => format!("{platform} {version}"),
        };
        let size = image["sizeBytes"].as_u64().unwrap_or(0);
        Some(RuntimeImage { id: id.clone(), name, size, deletable: image["deletable"].as_bool().unwrap_or(false) })
      })
      .collect();
    images.sort_by(|left, right| right.name.cmp(&left.name));
    Ok(images)
  }

  /// Makes a simulator of a device type that runs a runtime, and answers its UDID.
  pub fn create(&self, name: &str, device_type: &str, runtime: &str) -> Result<String, String> {
    check_simulator_name(name)?;
    check_identifier(device_type)?;
    check_identifier(runtime)?;
    let id = self.run(&["create", name, device_type, runtime], LONG, "Could not create the simulator")?;
    Ok(id.trim().to_owned())
  }

  /// Gives a simulator another name.
  pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
    check_id(id)?;
    check_simulator_name(name)?;
    self.run(&["rename", id, name], SHORT, "Could not rename the simulator").map(drop)
  }

  /// Erases everything on a simulator that is turned off.
  pub fn erase(&self, id: &str) -> Result<(), String> {
    check_id(id)?;
    self.run(&["erase", id], LONG, "Could not wipe the simulator").map(drop)
  }

  /// Removes a runtime disk image.
  pub fn delete_runtime(&self, id: &str) -> Result<(), String> {
    check_id(id)?;
    self.run(&["runtime", "delete", id], LONG, "Could not remove the runtime").map(drop)
  }
}

/// The arguments of `xcodebuild` that download the newest iOS runtime, or the version that is named.
pub fn runtime_download_arguments(version: &str) -> Result<Vec<String>, String> {
  let version = version.trim();
  let mut arguments = vec!["-downloadPlatform".to_owned(), "iOS".to_owned()];
  if !version.is_empty() {
    if !version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
      return Err("Enter a version such as 18.4, or a build number.".into());
    }
    arguments.extend(["-buildVersion".to_owned(), version.to_owned()]);
  }
  Ok(arguments)
}

/// How far a line of `xcodebuild`'s download says it is, in percent.
pub fn download_percent(line: &str) -> Option<f32> {
  let before = &line[..line.find('%')?];
  let start = before.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |at| at + 1);
  before[start..].parse().ok().filter(|percent| (0.0..=100.0).contains(percent))
}

/// The system images in a listing of `sdkmanager --list` that run on a processor of `abi`. An installed one is not listed again
/// among the offered ones.
pub fn parse_system_images(listing: &str, abi: &str) -> Vec<SystemImage> {
  let mut installed = None;
  let mut images: Vec<SystemImage> = Vec::new();
  for line in listing.split(['\n', '\r']).map(str::trim) {
    // The headings say which part of the listing follows; updates repeat what is installed.
    let heading = line.to_ascii_lowercase();
    if heading.starts_with("installed packages") {
      installed = Some(true);
    } else if heading.starts_with("available packages") {
      installed = Some(false);
    } else if heading.starts_with("available updates") {
      installed = None;
    }
    let Some(installed) = installed else { continue };
    let package = line.split('|').next().unwrap_or_default().trim();
    if is_image(package) && package.ends_with(&format!(";{abi}")) && !images.iter().any(|image| image.package == package) {
      images.push(SystemImage { package: package.to_owned(), installed });
    }
  }
  images
}

/// Whether text is the package name of a system image, with nothing that could be read as anything else.
fn is_image(package: &str) -> bool {
  package.split(';').count() == 4
    && package.starts_with("system-images;")
    && package.split(';').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
}

/// Checks the package name of a system image.
pub fn check_image(package: &str) -> Result<(), String> {
  if is_image(package) {
    Ok(())
  } else {
    Err("This is not the name of a system image.".into())
  }
}

/// The processor family of the system images that run on this computer.
pub fn host_abi() -> &'static str {
  if cfg!(target_arch = "aarch64") {
    "arm64-v8a"
  } else {
    "x86_64"
  }
}

/// The SDK's managers of virtual devices and packages.
#[derive(Clone, Debug)]
pub struct AvdManager {
  /// The SDK folder.
  root: PathBuf,
  /// Where the virtual devices are defined.
  avd_home: PathBuf,
}

impl AvdManager {
  /// The managers of the SDK whose emulator this machine has; `None` without one.
  pub fn system() -> Option<Self> {
    // A desktop app may not inherit the shell's variables, so the documented places of the SDK are looked at too.
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let usual = home.as_ref().map(|home| home.join(if cfg!(target_os = "macos") { "Library/Android/sdk" } else { "Android/Sdk" }));
    let named = ["ANDROID_HOME", "ANDROID_SDK_ROOT"].into_iter().filter_map(|name| std::env::var_os(name).map(PathBuf::from));
    let executable = if cfg!(windows) { "emulator.exe" } else { "emulator" };
    let root = named.chain(usual).find(|root| root.join("emulator").join(executable).is_file())?;
    let avd_home = std::env::var_os("ANDROID_AVD_HOME").map(PathBuf::from).or_else(|| home.map(|home| home.join(".android/avd")))?;
    Some(Self::at(root, avd_home))
  }

  /// The managers of the SDK in `root`, with the virtual devices defined in `avd_home`.
  pub fn at(root: PathBuf, avd_home: PathBuf) -> Self {
    Self { root, avd_home }
  }

  /// The SDK folder.
  pub fn root(&self) -> &Path {
    &self.root
  }

  /// A command for one of the command-line tools, with the Java that setup may have put beside them.
  fn command(&self, name: &str) -> Result<Command, String> {
    let program = self.root.join("cmdline-tools/latest/bin").join(name);
    if !program.is_file() {
      return Err("The Android command-line tools are missing. Set up the Android Emulator first.".into());
    }
    let mut command = Command::new(program);
    command.env("ANDROID_HOME", &self.root).env("LC_ALL", "C");
    let java = self.root.join(".runtime/temurin-21/Contents/Home");
    if java.join("bin/java").is_file() {
      command.env("JAVA_HOME", java);
    }
    Ok(command)
  }

  /// Runs a manager and answers what it printed.
  fn run(&self, command: &mut Command, limit: Duration, doing: &str) -> Result<String, String> {
    within(command, limit, None).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(|error| format!("{doing}: {error}"))
  }

  /// The system images that are installed, read from the SDK folder, which needs neither Java nor the network.
  pub fn installed_images(&self) -> Vec<SystemImage> {
    let folders = |path: &Path| -> Vec<(String, PathBuf)> {
      fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .collect()
    };
    let mut images = Vec::new();
    for (api, path) in folders(&self.root.join("system-images")) {
      for (tag, path) in folders(&path) {
        for (abi, _) in folders(&path) {
          let package = format!("system-images;{api};{tag};{abi}");
          if is_image(&package) && abi == host_abi() {
            images.push(SystemImage { package, installed: true });
          }
        }
      }
    }
    images.sort_by(|left, right| right.package.cmp(&left.package));
    images
  }

  /// Every system image for this computer, installed and offered; the offered ones are read from Google.
  pub fn images(&self) -> Result<Vec<SystemImage>, String> {
    let mut command = self.command("sdkmanager")?;
    command.arg(format!("--sdk_root={}", self.root.display())).arg("--list");
    let listing = self.run(&mut command, LISTING, "Could not list the system images")?;
    let mut images = parse_system_images(&listing, host_abi());
    images.sort_by(|left, right| right.package.cmp(&left.package));
    Ok(images)
  }

  /// The identifiers of the hardware profiles a virtual device can be made with.
  pub fn profiles(&self) -> Result<Vec<String>, String> {
    let mut command = self.command("avdmanager")?;
    command.args(["list", "device", "-c"]);
    let listing = self.run(&mut command, SHORT * 3, "Could not list the device types")?;
    // The tool can print its loading progress before the identifiers.
    let ids = listing.split(['\n', '\r']).map(str::trim);
    Ok(ids.filter(|line| !line.is_empty() && !line.starts_with('[') && !line.ends_with("...")).map(str::to_owned).collect())
  }

  /// Makes a virtual device with a system image and a hardware profile.
  pub fn create(&self, name: &str, package: &str, profile: &str) -> Result<(), String> {
    check_name(name)?;
    check_image(package)?;
    if profile.is_empty() || profile.starts_with('-') {
      return Err("Choose a device type.".into());
    }
    self.check_unused(name)?;
    let mut command = self.command("avdmanager")?;
    command.args(["create", "avd", "--name", name, "--package", package, "--device", profile]);
    self.run(&mut command, LONG, "Could not create the virtual device").map(drop)
  }

  /// Gives a virtual device that is turned off another name.
  pub fn rename(&self, name: &str, new_name: &str) -> Result<(), String> {
    check_name(name)?;
    check_name(new_name)?;
    self.stopped_folder(name)?;
    self.check_unused(new_name)?;
    let mut command = self.command("avdmanager")?;
    command.args(["move", "avd", "--name", name, "--rename", new_name]);
    self.run(&mut command, LONG, "Could not rename the virtual device").map(drop)
  }

  /// Erases the data of a virtual device that is turned off: installed apps, settings and snapshots. It starts as a new one.
  pub fn wipe(&self, name: &str) -> Result<(), String> {
    check_name(name)?;
    let folder = self.stopped_folder(name)?;
    let failed = |error: std::io::Error| format!("Could not wipe the virtual device: {error}");
    for entry in fs::read_dir(&folder).map_err(failed)? {
      let entry = entry.map_err(failed)?;
      let file = entry.file_name().to_string_lossy().into_owned();
      // Only what the emulator makes again from the system image; the definition and the SD card stay.
      if file == "snapshots" {
        fs::remove_dir_all(entry.path()).map_err(failed)?;
      } else if file.ends_with(".qcow2") || ["userdata-qemu.img", "cache.img", "encryptionkey.img"].contains(&file.as_str()) {
        fs::remove_file(entry.path()).map_err(failed)?;
      }
    }
    Ok(())
  }

  /// Removes an installed system image that no virtual device uses.
  pub fn delete_image(&self, package: &str) -> Result<(), String> {
    check_image(package)?;
    let folder = format!("{}/", package.replace(';', "/"));
    let user = fs::read_dir(&self.avd_home).into_iter().flatten().flatten().find(|entry| {
      let config = fs::read_to_string(entry.path().join("config.ini")).unwrap_or_default();
      config.lines().filter_map(|line| line.split_once('=')).any(|(key, value)| key.trim().starts_with("image.sysdir") && value.trim() == folder)
    });
    if let Some(user) = user {
      let name = user.file_name().to_string_lossy().trim_end_matches(".avd").to_owned();
      return Err(format!("The device {name} uses this system image. Delete the device first."));
    }
    let mut command = self.command("sdkmanager")?;
    command.arg(format!("--sdk_root={}", self.root.display())).args(["--uninstall", package]);
    self.run(&mut command, LONG, "Could not remove the system image").map(drop)
  }

  /// Refuses a name that a virtual device already has, so that nothing is overwritten.
  fn check_unused(&self, name: &str) -> Result<(), String> {
    if self.avd_home.join(format!("{name}.ini")).exists() {
      Err(format!("A device named {name} already exists."))
    } else {
      Ok(())
    }
  }

  /// The data folder of a virtual device that no emulator holds.
  fn stopped_folder(&self, name: &str) -> Result<PathBuf, String> {
    // The device's `.ini` file says where its folder is; a renamed device can keep the old folder name.
    let definition = fs::read_to_string(self.avd_home.join(format!("{name}.ini"))).unwrap_or_default();
    let named = definition.lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "path");
    let folder =
      named.map(|(_, path)| PathBuf::from(path.trim())).filter(|path| path.is_dir()).unwrap_or_else(|| self.avd_home.join(format!("{name}.avd")));
    if !folder.join("config.ini").is_file() {
      return Err("This Android device is no longer available. Refresh the device list.".into());
    }
    match folder.join("hardware-qemu.ini.lock").try_exists() {
      Ok(false) => Ok(folder),
      Ok(true) => Err("Turn the device off first.".into()),
      Err(error) => Err(format!("Could not check whether the emulator is running: {error}")),
    }
  }
}
