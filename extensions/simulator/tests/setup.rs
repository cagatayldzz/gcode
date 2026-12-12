//! Checks the Android setup with stand-ins for the SDK tools and a dialog that answers on the user's behalf.

use ws_extensions::TaskIo;
use ws_simulator::setup::{java_major, platform_for, progress};

/// The progress line of the SDK tools gives its percentage and step; other lines give nothing.
#[test]
fn progress_lines_are_read_from_the_sdk_tools() {
  assert_eq!(progress("[=====     ] 25% Downloading emulator-darwin.zip..."), Some((25., "Downloading emulator-darwin.zip...")));
  assert_eq!(progress("[=======================================] 100% Unzip"), Some((100., "Unzip")));
  assert_eq!(progress("Warning: no repositories"), None);
}

/// The Java version is read from the first line of `java -version`.
#[test]
fn the_java_version_is_read() {
  assert_eq!(java_major("openjdk version \"21.0.10\" 2026-01-20\nOpenJDK Runtime"), Some(21));
  assert_eq!(java_major("java version \"1.8.0_292\""), Some(1));
  assert_eq!(java_major("command not found"), None);
}

/// Both kinds of Mac have packages; another processor has none.
#[test]
fn packages_exist_for_both_kinds_of_mac() {
  assert_eq!(platform_for("aarch64").map(|platform| platform.abi), Some("arm64-v8a"));
  assert_eq!(platform_for("x86_64").map(|platform| platform.abi), Some("x86_64"));
  assert!(platform_for("riscv64").is_none());
  assert!(platform_for("aarch64").unwrap().archive.ends_with(".zip"));
}

/// Answers the questions of a setup and keeps what it was told.
struct Answers {
  accept: bool,
  reviewed: Vec<String>,
  lines: Vec<String>,
}

impl TaskIo for Answers {
  fn log(&mut self, line: &str) {
    self.lines.push(line.into());
  }

  fn progress(&mut self, _: Option<f32>, step: &str) {
    self.lines.push(step.into());
  }

  fn review(&mut self, _: &str, text: &str) -> bool {
    self.reviewed.push(text.into());
    self.accept
  }

  fn cancelled(&self) -> bool {
    false
  }
}

/// A fake SDK in a scratch folder: tools that log what they were asked and what they read.
#[cfg(unix)]
fn fake_sdk(sdk: &std::path::Path, log: &std::path::Path) {
  use std::os::unix::fs::PermissionsExt as _;
  let bin = sdk.join("cmdline-tools/latest/bin");
  std::fs::create_dir_all(&bin).unwrap();
  let write = |name: &str, body: String| {
    let path = bin.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
  };
  let log = log.display();
  // The license tool asks for each license and accepts it only when answered with y.
  write(
    "sdkmanager",
    format!(
      "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\ncase \"$*\" in\n  *--licenses*)\n    read -r review\n    read -r first\n    echo 'License text'\n    echo 'Accept? (y/N): '\n    [ \"$first\" = y ] && echo accepted >> '{log}' || echo declined >> '{log}'\n    ;;\nesac\n"
    ),
  );
  write("avdmanager", format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\ncase \"$*\" in *'list avd'*) echo Other;; esac\n"));
}

/// The setup shows the licenses first, accepts them only on request, then installs the packages and creates the device.
#[cfg(unix)]
#[test]
fn setup_installs_packages_only_after_the_licenses_are_accepted() {
  let temp = tempfile::tempdir().unwrap();
  let (sdk, log) = (temp.path().join("sdk"), temp.path().join("commands.log"));
  fake_sdk(&sdk, &log);
  let plan = ws_simulator::setup::Plan { sdk_root: sdk, cache_dir: temp.path().join("cache"), platform: platform_for("aarch64").unwrap() };
  let mut io = Answers { accept: true, reviewed: Vec::new(), lines: Vec::new() };
  ws_simulator::setup::install(&plan, Some(21), &mut io).unwrap();
  assert_eq!(io.reviewed.len(), 1);
  assert!(io.reviewed[0].contains("License text"));
  let commands = std::fs::read_to_string(log).unwrap();
  assert!(commands.contains("--licenses"));
  assert!(commands.contains("--install platform-tools emulator system-images;android-35;google_apis;arm64-v8a"));
  assert!(commands.contains("create avd --name Android_API_35"));
  // The review pass declined every license and the second pass accepted them, in that order.
  let declined = commands.find("declined").unwrap();
  assert!(commands.find("accepted").unwrap() > declined);
  assert!(commands.find("--install").unwrap() > commands.rfind("accepted").unwrap());
}

/// Declining the licenses stops the setup before anything is installed.
#[cfg(unix)]
#[test]
fn declining_the_licenses_installs_nothing() {
  let temp = tempfile::tempdir().unwrap();
  let (sdk, log) = (temp.path().join("sdk"), temp.path().join("commands.log"));
  fake_sdk(&sdk, &log);
  let plan = ws_simulator::setup::Plan { sdk_root: sdk, cache_dir: temp.path().join("cache"), platform: platform_for("x86_64").unwrap() };
  let mut io = Answers { accept: false, reviewed: Vec::new(), lines: Vec::new() };
  assert_eq!(ws_simulator::setup::install(&plan, Some(21), &mut io).unwrap_err(), "Setup cancelled.");
  let commands = std::fs::read_to_string(log).unwrap();
  assert!(!commands.contains("--install") && !commands.contains("create avd"));
}

/// A tools folder that is there without a working tool is not overwritten.
#[cfg(unix)]
#[test]
fn an_incomplete_tools_folder_is_left_alone() {
  let temp = tempfile::tempdir().unwrap();
  let sdk = temp.path().join("sdk");
  std::fs::create_dir_all(sdk.join("cmdline-tools/latest")).unwrap();
  let plan = ws_simulator::setup::Plan { sdk_root: sdk.clone(), cache_dir: temp.path().join("cache"), platform: platform_for("aarch64").unwrap() };
  let mut io = Answers { accept: true, reviewed: Vec::new(), lines: Vec::new() };
  let error = ws_simulator::setup::install(&plan, Some(21), &mut io).unwrap_err();
  assert!(error.contains("incomplete"));
  assert!(sdk.join("cmdline-tools/latest").is_dir());
}
