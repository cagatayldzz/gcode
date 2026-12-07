//! Exercise Android setup with local fake SDK tools and interactive input.

/// The setup preserves existing command-line tools and forwards license answers to sdkmanager.
#[cfg(unix)]
#[test]
fn setup_installs_packages_only_after_interactive_license_responses() {
  use std::{
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    process::{Command, Stdio},
  };
  let temp = tempfile::tempdir().unwrap();
  let sdk = temp.path().join("sdk");
  let bin = sdk.join("cmdline-tools/latest/bin");
  let commands = temp.path().join("commands");
  std::fs::create_dir_all(&bin).unwrap();
  std::fs::create_dir_all(&commands).unwrap();
  let write_executable = |path: &std::path::Path, content: &str| {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
  };
  write_executable(&commands.join("java"), "#!/bin/sh\nprintf 'openjdk version \"21.0.10\"\\n' >&2\n");
  write_executable(&commands.join("uname"), "#!/bin/sh\nprintf 'arm64\\n'\n");
  write_executable(
    &bin.join("sdkmanager"),
    "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SETUP_TEST_LOG\"\ncase \"$*\" in *--licenses*) read -r response; [ \"$response\" = y ] ;; esac\n",
  );
  write_executable(&bin.join("avdmanager"), "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$SETUP_TEST_LOG\"\n");
  let log = temp.path().join("commands.log");
  let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", commands.display());
  let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/simulator/native/android-setup.sh");
  let mut child = Command::new("bash")
    .arg(script)
    .env("HOME", temp.path())
    .env("ANDROID_HOME", &sdk)
    .env("PATH", path)
    .env("SETUP_TEST_LOG", &log)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child.stdin.take().unwrap().write_all(b"y\ny\n").unwrap();
  let output = child.wait_with_output().unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  let commands = std::fs::read_to_string(log).unwrap();
  assert!(commands.contains("--licenses"));
  assert!(commands.contains("system-images;android-35;google_apis;arm64-v8a"));
  assert!(commands.contains("create avd --name Android_API_35"));
}

/// Declining the setup leaves the SDK directory untouched.
#[cfg(unix)]
#[test]
fn declining_setup_does_not_create_an_sdk() {
  use std::{
    io::Write as _,
    process::{Command, Stdio},
  };
  let temp = tempfile::tempdir().unwrap();
  let sdk = temp.path().join("sdk");
  let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/simulator/native/android-setup.sh");
  let mut child = Command::new("bash").arg(script).env("ANDROID_HOME", &sdk).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
  child.stdin.take().unwrap().write_all(b"n\n").unwrap();
  assert!(child.wait().unwrap().success());
  assert!(!sdk.exists());
}
