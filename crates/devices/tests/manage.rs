//! Creating and removing devices and runtimes, against stand-ins for `simctl` and the SDK's managers.

#![cfg(unix)]

use std::{
  fs,
  path::{Path, PathBuf},
};
use ws_devices::{download_percent, parse_system_images, runtime_download_arguments, AvdManager, Simctl};

/// An SDK folder whose managers are the stand-in, and an empty folder of virtual devices. The managers are links: Linux refuses
/// to run a file another test may still hold open for writing.
fn sdk() -> (tempfile::TempDir, AvdManager, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sdk-manager.sh");
  let tools = folder.path().join("cmdline-tools/latest/bin");
  fs::create_dir_all(&tools).unwrap();
  for name in ["sdkmanager", "avdmanager"] {
    std::os::unix::fs::symlink(&fixture, tools.join(name)).unwrap();
  }
  let avd_home = folder.path().join("avd");
  fs::create_dir_all(&avd_home).unwrap();
  (folder, AvdManager::at(tools.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf(), avd_home.clone()), avd_home)
}

/// A virtual device with its definition, data and a snapshot.
fn device(avd_home: &Path, name: &str) -> PathBuf {
  let folder = avd_home.join(format!("{name}.avd"));
  fs::create_dir_all(folder.join("snapshots")).unwrap();
  for file in ["config.ini", "userdata.img", "userdata-qemu.img", "cache.img.qcow2"] {
    fs::write(folder.join(file), "image.sysdir.1=system-images/android-36/google_apis/arm64-v8a/\n").unwrap();
  }
  fs::write(avd_home.join(format!("{name}.ini")), format!("path={}\n", folder.display())).unwrap();
  folder
}

#[test]
fn images_are_read_from_their_part_of_the_listing_for_one_processor() {
  let listing = "Installed packages:\n system-images;android-36;google_apis;arm64-v8a | 7\nAvailable Packages:\n \
    system-images;android-36;google_apis;arm64-v8a | 7\n system-images;android-35;default;arm64-v8a | 2\n system-images;android-35;default;x86_64 | 2\n";
  let images = parse_system_images(listing, "arm64-v8a");
  let found: Vec<(&str, bool)> = images.iter().map(|image| (image.package.as_str(), image.installed)).collect();
  assert_eq!(found, [("system-images;android-36;google_apis;arm64-v8a", true), ("system-images;android-35;default;arm64-v8a", false)]);
  assert_eq!(images[0].label(), "Android API 36 · google_apis");
}

#[test]
fn device_types_leave_out_the_loading_lines() {
  let (_folder, manager, _) = sdk();
  assert_eq!(manager.profiles().unwrap(), ["pixel_7", "Nexus 5X"]);
}

#[test]
fn a_device_is_not_created_over_another() {
  let (folder, manager, avd_home) = sdk();
  device(&avd_home, "Taken");
  let package = "system-images;android-36;google_apis;arm64-v8a";
  assert!(manager.create("Taken", package, "pixel_7").is_err());
  assert!(manager.create("-bad", package, "pixel_7").is_err());
  manager.create("Phone", package, "pixel_7").unwrap();
  let log = fs::read_to_string(folder.path().join("log")).unwrap();
  assert_eq!(log, format!("avdmanager create avd --name Phone --package {package} --device pixel_7\n"));
}

#[test]
fn wiping_removes_data_and_keeps_the_definition() {
  let (_folder, manager, avd_home) = sdk();
  let folder = device(&avd_home, "Phone");
  fs::write(folder.join("hardware-qemu.ini.lock"), "1").unwrap();
  assert!(manager.wipe("Phone").is_err());
  fs::remove_file(folder.join("hardware-qemu.ini.lock")).unwrap();
  manager.wipe("Phone").unwrap();
  assert!(folder.join("config.ini").is_file() && folder.join("userdata.img").is_file());
  assert!(!folder.join("userdata-qemu.img").exists() && !folder.join("cache.img.qcow2").exists() && !folder.join("snapshots").exists());
}

#[test]
fn an_image_in_use_is_not_removed() {
  let (folder, manager, avd_home) = sdk();
  device(&avd_home, "Phone");
  let error = manager.delete_image("system-images;android-36;google_apis;arm64-v8a").unwrap_err();
  assert!(error.contains("Phone"), "{error}");
  assert!(!folder.path().join("log").exists());
  manager.delete_image("system-images;android-35;default;arm64-v8a").unwrap();
}

#[test]
fn runtimes_offer_phones_and_tablets_of_ios() {
  let tool = Simctl::with_program(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xcrun"));
  let runtimes = tool.runtimes().unwrap();
  assert_eq!(runtimes.len(), 1);
  assert_eq!(runtimes[0].device_types.len(), 1);
  let images = tool.runtime_images().unwrap();
  assert_eq!(images[0].name, "iOS 18.0 (22A3351)");
  assert!(images[0].deletable);
  let id = tool.create("Test phone", &runtimes[0].device_types[0].id, &runtimes[0].id).unwrap();
  assert_eq!(id, "0A1B2C3D-1111-4000-8000-000000000000");
  assert!(tool.create("Test phone", "all", &runtimes[0].id).is_err());
}

#[test]
fn a_runtime_download_takes_only_a_version() {
  assert_eq!(runtime_download_arguments(" ").unwrap(), ["-downloadPlatform", "iOS"]);
  assert_eq!(runtime_download_arguments("18.4").unwrap(), ["-downloadPlatform", "iOS", "-buildVersion", "18.4"]);
  assert!(runtime_download_arguments("18.4 -x").is_err());
  assert_eq!(download_percent("Downloading iOS 18.4 Simulator: 12.5% (1 GB of 8 GB)"), Some(12.5));
  assert_eq!(download_percent("Preparing"), None);
}
