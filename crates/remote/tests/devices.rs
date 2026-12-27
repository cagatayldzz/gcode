//! The devices a phone views and controls, against stand-ins for `xcrun simctl`, AXe, `adb` and the emulator: rotation and
//! touches on both platforms, that input reaches only the named device, and that a connection left alone is given up.

#![cfg(unix)]

use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{ImageFormat, RgbImage};
use serde_json::Value;
use std::{
  fs,
  path::{Path, PathBuf},
  thread,
  time::{Duration, Instant},
};
use ws_devices::{Android, Axe, Simctl, Toolbox};
use ws_remote::{DeviceAction, Hub, Limits, TouchStroke};

/// The two simulators of the stand-in.
const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const SECOND: &str = "22222222-2222-4222-8222-222222222222";

/// The virtual device of the stand-in.
const PIXEL: &str = "android:Pixel_9";

/// A file of the stand-ins.
fn fixture(name: &str) -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// Gives a stand-in's screen a picture of this size.
fn screen(folder: &Path, width: u32, height: u32) {
  RgbImage::new(width, height).save_with_format(folder.join("ios-screen"), ImageFormat::Jpeg).unwrap();
  RgbImage::new(width, height).save_with_format(folder.join("android-screen"), ImageFormat::Png).unwrap();
}

/// A folder with the stand-ins and a hub that uses them.
fn hub(limits: Limits) -> (tempfile::TempDir, Hub) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().to_path_buf();
  for (name, script) in [("xcrun", "phone-xcrun.sh"), ("axe", "phone-axe.sh"), ("adb", "phone-adb.sh"), ("emulator", "phone-emulator.sh")] {
    std::os::unix::fs::symlink(fixture(script), root.join(name)).unwrap();
  }
  let devices = |id: &str, name: &str| format!(r#"{{"udid":"{id}","name":"{name}","state":"Booted"}}"#);
  let listing =
    format!(r#"{{"devices":{{"com.apple.CoreSimulator.SimRuntime.iOS-18-0":[{},{}]}}}}"#, devices(FIRST, "iPhone A"), devices(SECOND, "iPhone B"));
  fs::write(root.join("devices.json"), listing).unwrap();
  screen(&root, 100, 200);
  let at = root.clone();
  let tools = move || Toolbox {
    simctl: Some(Simctl::with_program(at.join("xcrun"))),
    android: Ok(Android::at(at.join("adb"), at.join("emulator"), None)),
    axe: Some(Axe::with_program(at.join("axe"))),
  };
  let hub = Hub::with(tools, root.join("scratch"), root.join("recordings"), limits);
  (folder, hub)
}

/// Waits until `ready` holds.
fn wait(what: &str, ready: impl Fn() -> bool) {
  let deadline = Instant::now() + Duration::from_secs(20);
  while !ready() {
    assert!(Instant::now() < deadline, "{what}");
    thread::sleep(Duration::from_millis(20));
  }
}

/// The listed device with this id.
fn listed(hub: &Hub, id: &str) -> Value {
  let list = hub.list();
  list["devices"].as_array().unwrap().iter().find(|device| device["id"] == id).unwrap_or_else(|| panic!("{id} in {list}")).clone()
}

/// Starts a device and waits until it is connected.
fn connect(hub: &Hub, id: &str) {
  hub.act(id, DeviceAction::Start).unwrap();
  wait("the device connects", || listed(hub, id)["attached"] == true);
}

/// The lines a stand-in recorded.
fn log(folder: &Path, name: &str) -> Vec<String> {
  fs::read_to_string(folder.join(name)).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A tap at a place of a picture of this size.
fn tap(hub: &Hub, id: &str, (x, y): (u16, u16), (width, height): (u32, u32)) {
  hub.touch(id, TouchStroke::Down, x, y, width, height).unwrap();
  hub.touch(id, TouchStroke::Up, x, y, width, height).unwrap();
}

#[test]
fn both_platforms_are_listed_and_a_screen_needs_a_connection() {
  let (_folder, hub) = hub(Limits::default());
  assert_eq!(listed(&hub, FIRST)["platform"], "ios");
  assert_eq!(listed(&hub, PIXEL)["name"], "Pixel 9");
  assert_eq!(listed(&hub, PIXEL)["state"], "on");
  assert_eq!(hub.frame(PIXEL, 800, 60).unwrap()["detached"], true);
  assert!(hub.touch(PIXEL, TouchStroke::Down, 0, 0, 100, 200).is_err());
  assert!(hub.act("android:Nothing", DeviceAction::Start).is_err());
}

#[test]
fn a_picture_is_scaled_and_names_the_size_of_the_screen() {
  let (folder, hub) = hub(Limits::default());
  connect(&hub, PIXEL);
  screen(folder.path(), 720, 1600);
  let frame = hub.frame(PIXEL, 800, 60).unwrap();
  assert_eq!((frame["width"].as_u64(), frame["height"].as_u64()), (Some(720), Some(1600)));
  let bytes = STANDARD.decode(frame["image"].as_str().unwrap()).unwrap();
  let picture = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).unwrap();
  assert_eq!((picture.width(), picture.height()), (360, 800));
}

#[test]
fn touches_follow_a_rotated_android_screen() {
  let (folder, hub) = hub(Limits::default());
  connect(&hub, PIXEL);
  tap(&hub, PIXEL, (5_000, 2_500), (100, 200));
  wait("the upright tap", || log(folder.path(), "adb.log").iter().any(|line| line == "-s emulator-1 emu event mouse 50 50 0 0"));
  screen(folder.path(), 200, 100);
  let frame = hub.frame(PIXEL, 800, 60).unwrap();
  assert_eq!((frame["width"].as_u64(), frame["height"].as_u64()), (Some(200), Some(100)));
  tap(&hub, PIXEL, (5_000, 2_500), (200, 100));
  wait("the turned tap", || log(folder.path(), "adb.log").iter().any(|line| line == "-s emulator-1 shell input motionevent UP 100 25"));
}

#[test]
fn touches_follow_a_rotated_simulator_and_reach_only_the_named_one() {
  let (folder, hub) = hub(Limits::default());
  connect(&hub, FIRST);
  connect(&hub, SECOND);
  tap(&hub, FIRST, (2_500, 5_000), (100, 200));
  wait("the tap on the first", || log(folder.path(), "axe.log").len() == 2);
  // The picture of the second lies on its side: the screen's sides are the other way round.
  tap(&hub, SECOND, (2_500, 5_000), (200, 100));
  wait("the tap on the second", || log(folder.path(), "axe.log").len() == 4);
  let commands = log(folder.path(), "axe.log");
  assert_eq!(commands[0], format!("{FIRST} touch -x 100 -y 400 --down"));
  assert_eq!(commands[3], format!("{SECOND} touch -x 200 -y 200 --up"));
  // AXe names its simulator, so Home works beside another one.
  hub.act(FIRST, DeviceAction::Home).unwrap();
  assert_eq!(log(folder.path(), "axe.log")[4], format!("{FIRST} button home"));
  // Apple's menu acts on whichever simulator is in front, so it is not used while two run.
  assert!(hub.act(FIRST, DeviceAction::Rotate).unwrap_err().contains("Several simulators"));
}

#[test]
fn a_connection_left_alone_is_given_up_and_its_finger_lifted() {
  let limits = Limits { finger: Duration::from_millis(100), idle: Duration::from_millis(600), ..Limits::default() };
  let (folder, hub) = hub(limits);
  connect(&hub, FIRST);
  hub.touch(FIRST, TouchStroke::Down, 5_000, 5_000, 100, 200).unwrap();
  wait("the finger is lifted", || log(folder.path(), "axe.log").iter().any(|line| line.ends_with("--up")));
  // A move that arrives after the lift does not put the finger down again.
  hub.touch(FIRST, TouchStroke::Move, 1_000, 1_000, 100, 200).unwrap();
  thread::sleep(Duration::from_millis(900));
  assert_eq!(hub.frame(FIRST, 800, 60).unwrap()["detached"], true);
  assert_eq!(listed(&hub, FIRST)["attached"], false);
  assert_eq!(log(folder.path(), "axe.log").len(), 2);
}

#[test]
fn a_build_of_the_project_is_installed_and_no_other_file() {
  let (folder, hub) = hub(Limits::default());
  connect(&hub, PIXEL);
  let project = folder.path().join("project");
  fs::create_dir_all(project.join("app/build/outputs/apk")).unwrap();
  fs::write(project.join("app/build/outputs/apk/app-debug.apk"), "").unwrap();
  let named = project.to_string_lossy().into_owned();
  let builds = hub.act(PIXEL, DeviceAction::Builds { project: named.clone() }).unwrap();
  assert_eq!(builds["builds"][0]["path"], "app/build/outputs/apk/app-debug.apk");
  let other = DeviceAction::Install { project: named.clone(), build: "../adb".into() };
  assert!(hub.act(PIXEL, other).is_err());
  hub.act(PIXEL, DeviceAction::Install { project: named, build: "app/build/outputs/apk/app-debug.apk".into() }).unwrap();
  wait("the app is installed", || listed(&hub, PIXEL)["message"].as_str().is_some());
  assert_eq!(listed(&hub, PIXEL)["failed"], false);
  assert!(log(folder.path(), "adb.log").iter().any(|line| line.starts_with("-s emulator-1 install -r ")));
}

#[test]
fn screenshots_logs_and_links_work_and_a_device_is_turned_off() {
  let (folder, hub) = hub(Limits::default());
  connect(&hub, PIXEL);
  let shot = hub.act(PIXEL, DeviceAction::Screenshot).unwrap();
  assert!(STANDARD.decode(shot["data"].as_str().unwrap()).unwrap().starts_with(b"\x89PNG"));
  assert_eq!(hub.act(PIXEL, DeviceAction::Logs).unwrap()["text"], "a line of the log");
  assert!(hub.act(PIXEL, DeviceAction::Link { url: "no scheme".into() }).is_err());
  hub.act(PIXEL, DeviceAction::Link { url: "myapp://item".into() }).unwrap();
  assert!(log(folder.path(), "adb.log").iter().any(|line| line.contains("am start") && line.contains("myapp://item")));
  hub.act(PIXEL, DeviceAction::Stop).unwrap();
  wait("the device is off", || listed(&hub, PIXEL)["state"] == "off");
  assert_eq!(listed(&hub, PIXEL)["attached"], false);
}
