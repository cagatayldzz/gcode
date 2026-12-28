//! The devices the window shows and controls itself. An iOS simulator goes through Apple's `simctl` (and AXe for touches), an
//! Android emulator through `adb`, with arguments fixed here; a device is only named by its UDID or its virtual device name.

mod android;
mod builds;
mod catalog;
mod console;
mod device;
mod finger;
mod lifecycle;
mod live;
mod manage;
mod run;
mod shrink;
mod stream;
mod tools;
mod touch;

pub use android::{screen_size, smaller_screen, Android};
pub use builds::{builds, Build};
pub use catalog::{IosEntry, Toolbox};
pub use console::Console;
pub use device::{Device, Picture, Place, Shown, Stroke, ANDROID_PREFIX};
pub use finger::Finger;
pub use lifecycle::Boot;
pub use live::{Endpoint, Live, Shot};
pub use manage::{
  check_image, download_percent, host_abi, parse_system_images, runtime_download_arguments, AvdManager, DeviceType, Runtime, RuntimeImage,
  SystemImage,
};
pub use stream::{Geometry, Stream, STREAM_SCALE};
pub use tools::{check_link, Recording};
pub use touch::Axe;
pub use ws_process::{CancelToken, CANCELLED};

use std::{
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::Duration,
};

/// The services [`Simctl::slim`] stops, one on a line.
const SLIM_SERVICES: &str = include_str!("slim_services.txt");

/// The scale of the built-in screen, wherever the device's description keeps it.
fn screen_scale(value: &serde_json::Value) -> Option<f32> {
  match value {
    serde_json::Value::Object(fields) => {
      let found = fields.get("ArtworkDeviceScaleFactor").or_else(|| fields.get("main-screen-scale")).and_then(serde_json::Value::as_f64);
      found.map(|scale| scale as f32).or_else(|| fields.values().find_map(screen_scale))
    }
    serde_json::Value::Array(items) => items.iter().find_map(screen_scale),
    _ => None,
  }
}

/// How long a quick question to a simulator may take.
const SHORT: Duration = Duration::from_secs(20);

/// How long booting, waiting for a boot and shutting down may take.
const LONG: Duration = Duration::from_secs(180);

/// The light or dark look of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
  Light,
  Dark,
}

impl Appearance {
  /// The word `simctl` uses.
  fn word(self) -> &'static str {
    match self {
      Appearance::Light => "light",
      Appearance::Dark => "dark",
    }
  }

  /// The other look.
  pub fn other(self) -> Appearance {
    match self {
      Appearance::Light => Appearance::Dark,
      Appearance::Dark => Appearance::Light,
    }
  }
}

/// The size of the text on a device, as the four choices of the device menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSize {
  Small,
  Default,
  Large,
  ExtraLarge,
}

impl TextSize {
  /// Every size, from the smallest.
  pub const ALL: [TextSize; 4] = [TextSize::Small, TextSize::Default, TextSize::Large, TextSize::ExtraLarge];

  /// The word `simctl` uses.
  fn word(self) -> &'static str {
    match self {
      TextSize::Small => "small",
      TextSize::Default => "medium",
      TextSize::Large => "large",
      TextSize::ExtraLarge => "extra-large",
    }
  }

  /// The size a `simctl` word names; `None` for the accessibility sizes, which the menu does not offer.
  pub fn from_word(word: &str) -> Option<TextSize> {
    TextSize::ALL.into_iter().find(|size| size.word() == word.trim())
  }

  /// The name shown in the menu.
  pub fn label(self) -> &'static str {
    match self {
      TextSize::Small => "Small",
      TextSize::Default => "Default",
      TextSize::Large => "Large",
      TextSize::ExtraLarge => "Extra large",
    }
  }
}

/// The simulator tool: the program that is run as `<program> simctl …`. Tests give a stand-in program.
#[derive(Clone, Debug)]
pub struct Simctl {
  program: PathBuf,
}

impl Default for Simctl {
  /// Xcode's own tool, found through `xcrun`.
  fn default() -> Self {
    Self { program: PathBuf::from("xcrun") }
  }
}

impl Simctl {
  /// A tool run as `program simctl …`.
  pub fn with_program(program: impl Into<PathBuf>) -> Self {
    Self { program: program.into() }
  }

  /// Runs one `simctl` command and answers what it printed. A command that fails or is too slow is described after `doing`.
  fn run(&self, arguments: &[&str], limit: Duration, doing: &str) -> Result<String, String> {
    self.run_until(arguments, limit, doing, None)
  }

  /// Like [`Self::run`], and stops the command when asked to.
  fn run_until(&self, arguments: &[&str], limit: Duration, doing: &str, cancel: Option<&CancelToken>) -> Result<String, String> {
    let invocation = ws_process::Invocation::new(self.program.to_string_lossy().into_owned())
      .args(std::iter::once("simctl").chain(arguments.iter().copied()))
      .timeout(limit);
    match ws_process::run(&invocation, cancel) {
      Ok(output) if output.success => Ok(output.stdout),
      Ok(output) => Err(format!("{doing}: {}", output.stderr.trim())),
      Err(failure) => Err(format!("{doing}: {}", failure.detail())),
    }
  }

  /// Boots the device if it is not running and waits until it is ready, so that its screen can be taken. `progress` is told each
  /// new stage. A start that is given up turns the device off again only when this start turned it on.
  pub fn boot(&self, id: &str, cancel: &CancelToken, progress: &dyn Fn(&str)) -> Result<(), String> {
    check_id(id)?;
    let was_running = self.booted(id);
    let result = (|| {
      if !was_running {
        progress("Starting the simulator…");
        // A device that is already running answers the boot with an error; the wait below says whether it is up.
        let started = self.run_until(&["boot", id], LONG, "Could not start the device", Some(cancel));
        match started {
          Err(error) if !error.contains("current state: Booted") => return Err(error),
          _ => {}
        }
      }
      progress("Waiting for iOS to finish starting…");
      self.run_until(&["bootstatus", id], LONG, "Could not wait for the device to start", Some(cancel)).map(|_| ())
    })();
    if cancel.is_cancelled() {
      if !was_running {
        let _ = self.shutdown(id);
      }
      return Err(CANCELLED.into());
    }
    result
  }

  /// A picture of the device's screen, as the bytes of a JPEG. It is written to a file of its own and read back, because `simctl` does
  /// not write a picture to a pipe. This is called many times a second, so it does not write to the activity log.
  pub fn frame(&self, id: &str, scratch: &Path) -> Result<Vec<u8>, String> {
    check_id(id)?;
    let file = scratch.join(format!("{id}.jpg"));
    let status = Command::new(&self.program)
      .args(["simctl", "io", id, "screenshot", "--type=jpeg"])
      .arg(&file)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .status()
      .map_err(|error| format!("Could not take a picture of the screen: {error}"))?;
    if !status.success() {
      return Err("Could not take a picture of the screen. The device may have been turned off.".into());
    }
    let bytes = std::fs::read(&file).map_err(|error| format!("Could not read the picture of the screen: {error}"))?;
    let _ = std::fs::remove_file(&file);
    Ok(bytes)
  }

  /// Saves a picture of the screen, as a PNG, to `target`.
  pub fn save_screenshot(&self, id: &str, target: &Path) -> Result<(), String> {
    check_id(id)?;
    let target = target.to_string_lossy();
    self.run(&["io", id, "screenshot", "--type=png", &target], SHORT, "Could not save the screenshot").map(|_| ())
  }

  /// The look the device has now.
  pub fn appearance(&self, id: &str) -> Result<Appearance, String> {
    check_id(id)?;
    let answer = self.run(&["ui", id, "appearance"], SHORT, "Could not read the look of the device")?;
    Ok(if answer.trim() == "dark" { Appearance::Dark } else { Appearance::Light })
  }

  /// Gives the device a look.
  pub fn set_appearance(&self, id: &str, appearance: Appearance) -> Result<(), String> {
    check_id(id)?;
    self.run(&["ui", id, "appearance", appearance.word()], SHORT, "Could not change the look of the device").map(|_| ())
  }

  /// The size of text the device has now; the default when it is one of the accessibility sizes.
  pub fn text_size(&self, id: &str) -> Result<TextSize, String> {
    check_id(id)?;
    let answer = self.run(&["ui", id, "content_size"], SHORT, "Could not read the text size of the device")?;
    Ok(TextSize::from_word(&answer).unwrap_or(TextSize::Default))
  }

  /// Gives the device a size of text.
  pub fn set_text_size(&self, id: &str, size: TextSize) -> Result<(), String> {
    check_id(id)?;
    self.run(&["ui", id, "content_size", size.word()], SHORT, "Could not change the text size of the device").map(|_| ())
  }

  /// Stops the background services a development device does not need (search, Siri, photo analysis, news and the like), so that it
  /// takes less of the computer. It lasts until the device is turned off. A service this system does not have is passed over.
  pub fn slim(&self, id: &str) -> Result<(), String> {
    check_id(id)?;
    for service in SLIM_SERVICES.lines().filter(|line| !line.trim().is_empty()) {
      let _ = self.run(&["spawn", id, "launchctl", "bootout", &format!("system/{}", service.trim())], SHORT, "Could not stop a service");
    }
    Ok(())
  }

  /// Whether the device is running already.
  pub fn booted(&self, id: &str) -> bool {
    self.run(&["list", "devices", "booted"], SHORT, "Could not list the devices").is_ok_and(|listing| listing.contains(id))
  }

  /// The pixels of the device's screen that make one point, which is what touches are given in.
  pub fn scale(&self, id: &str) -> Result<f32, String> {
    check_id(id)?;
    let listing = self.run(&["list", "-j"], SHORT, "Could not read the devices")?;
    let listing: serde_json::Value = serde_json::from_str(&listing).map_err(|error| format!("Could not read the devices: {error}"))?;
    let text = |value: &serde_json::Value, key: &str| value.get(key).and_then(|value| value.as_str()).map(str::to_owned);
    let kind = listing["devices"]
      .as_object()
      .into_iter()
      .flat_map(|runtimes| runtimes.values())
      .filter_map(|devices| devices.as_array())
      .flatten()
      .find(|device| text(device, "udid").as_deref() == Some(id))
      .and_then(|device| text(device, "deviceTypeIdentifier"))
      .ok_or("The device is not listed.")?;
    let bundle = listing["devicetypes"]
      .as_array()
      .and_then(|types| types.iter().find(|one| text(one, "identifier").as_deref() == Some(kind.as_str())))
      .and_then(|one| text(one, "bundlePath"))
      .ok_or("The kind of the device is not listed.")?;
    let file = format!("{bundle}/Contents/Resources/capabilities.plist");
    let invocation = ws_process::Invocation::new("plutil").args(["-convert", "json", "-o", "-", &file]).timeout(SHORT);
    let output = ws_process::run(&invocation, None).map_err(|failure| failure.detail())?;
    let capabilities: serde_json::Value = serde_json::from_str(&output.stdout).map_err(|error| format!("Could not read the screen: {error}"))?;
    screen_scale(&capabilities).ok_or_else(|| "The device does not say how its screen is scaled.".to_owned())
  }

  /// Turns the device off.
  pub fn shutdown(&self, id: &str) -> Result<(), String> {
    check_id(id)?;
    match self.run(&["shutdown", id], LONG, "Could not turn the device off") {
      Ok(_) => Ok(()),
      // A device that is already off is what was asked for: `simctl` answers that with an error that says nothing more.
      Err(message) if message.contains("current state: Shutdown") => Ok(()),
      Err(message) => Err(message),
    }
  }
}

/// A hardware control of the device that Simulator offers in its Device menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hardware {
  /// The home button.
  Home,
  /// A quarter turn of the device to the left.
  RotateLeft,
}

impl Hardware {
  /// The name of the menu item.
  fn item(self) -> &'static str {
    match self {
      Hardware::Home => "Home",
      Hardware::RotateLeft => "Rotate Left",
    }
  }
}

/// The script that chooses an item of Simulator's Device menu; it is a file of its own, built in here.
const DEVICE_MENU_SCRIPT: &str = include_str!("device_menu.applescript");

/// Presses a hardware control of the device Simulator shows in front. `simctl` has no command for these, so the menu item is chosen
/// through the system's scripting, which asks the user once to let the app control the computer.
pub fn press(hardware: Hardware) -> Result<(), String> {
  let invocation = ws_process::Invocation::new("osascript").args(["-e", DEVICE_MENU_SCRIPT, hardware.item()]).timeout(LONG);
  match ws_process::run(&invocation, None) {
    Ok(output) if output.success => Ok(()),
    Ok(output) => {
      let detail = output.stderr.trim().to_string();
      // The most common failure is the permission to control the computer, which is given in System Settings.
      if detail.contains("not allowed") || detail.contains("-1719") || detail.contains("-25211") {
        Err("Allow this app to control the computer in System Settings, under Privacy & Security, Accessibility, then try again.".into())
      } else {
        Err(format!("Could not use the device's button: {detail}"))
      }
    }
    Err(failure) => Err(format!("Could not use the device's button: {}", failure.detail())),
  }
}

/// A UDID is letters, digits and dashes: nothing else is passed on to the tool.
fn check_id(id: &str) -> Result<(), String> {
  if !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
    Ok(())
  } else {
    Err("This is not the id of a device.".into())
  }
}

/// Stops a program that was started here, without ever waiting on the caller's thread: one that holds a simulator which is being
/// turned off can take very long to go.
fn stop_in_background(mut child: std::process::Child) {
  let _ = child.kill();
  std::thread::spawn(move || {
    let _ = child.wait();
  });
}
