//! An update that fails any check is refused and leaves the installed app as it was.

#[cfg(target_os = "macos")]
use std::{fs, path::Path};
use ws_updater::check_team;
#[cfg(target_os = "macos")]
use ws_updater::Release;

/// The update is signed by the team built into the app, or else by the team of the installed app; with neither it is refused.
#[test]
fn an_update_needs_the_expected_signing_team() {
  assert!(check_team(Some("TEAM1"), None, Some("TEAM1")).is_ok());
  assert!(check_team(None, Some("TEAM1"), Some("TEAM1")).is_ok());
  assert!(check_team(Some("TEAM1"), Some("OTHER"), Some("OTHER")).is_err(), "the built-in team wins over the installed one");
  assert!(check_team(Some("TEAM1"), None, Some("OTHER")).is_err());
  assert!(check_team(None, Some("TEAM1"), None).is_err());
  assert!(check_team(None, None, Some("TEAM1")).is_err());
  assert!(check_team(Some(""), None, None).is_err());
}

/// The release a test pretends to have downloaded.
#[cfg(target_os = "macos")]
fn release() -> Release {
  let name = format!("{}-desktop-v2.0.0-macos-arm64.zip", ws_product::NAME);
  Release {
    version: "2.0.0".into(),
    tag: "desktop-v2.0.0".into(),
    notes: String::new(),
    page_url: String::new(),
    archive_url: String::new(),
    checksums_url: String::new(),
    signature_url: None,
    archive_name: name,
  }
}

/// The SHA-256 of a file as the system tool prints it.
#[cfg(target_os = "macos")]
fn digest(path: &Path) -> String {
  let output = std::process::Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(path).output().unwrap();
  String::from_utf8_lossy(&output.stdout).split_whitespace().next().unwrap().to_owned()
}

/// A wrong checksum, a broken archive and an unsigned app are each refused without a change to the installed app.
#[cfg(target_os = "macos")]
#[test]
fn a_failed_verification_leaves_the_installed_app_untouched() {
  let temp = tempfile::tempdir().unwrap();
  let app_name = format!("{}.app", ws_product::NAME);
  let installed = temp.path().join(&app_name);
  fs::create_dir_all(installed.join("Contents")).unwrap();
  fs::write(installed.join("Contents/marker"), "installed").unwrap();
  let release = release();

  // An unsigned bundle, zipped the way a release is.
  let source = temp.path().join("source").join(&app_name);
  fs::create_dir_all(source.join("Contents/MacOS")).unwrap();
  fs::write(source.join("Contents/MacOS").join(ws_product::NAME), "#!/bin/sh\n").unwrap();
  let unsigned = temp.path().join("unsigned.zip");
  let zipped = std::process::Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&source).arg(&unsigned).status().unwrap();
  assert!(zipped.success());

  let cases: [(&str, Vec<u8>, bool); 3] = [
    ("checksum", fs::read(&unsigned).unwrap(), false),
    ("malformed", b"this is not a zip archive".to_vec(), true),
    ("unsigned", fs::read(&unsigned).unwrap(), true),
  ];
  for (name, bytes, matching) in cases {
    let directory = temp.path().join(name);
    fs::create_dir(&directory).unwrap();
    let archive = directory.join(&release.archive_name);
    fs::write(&archive, bytes).unwrap();
    let hash = if matching { digest(&archive) } else { "0".repeat(64) };
    let listing = format!("{hash}  {}\n", release.archive_name);
    assert!(ws_updater::verify_download(&release, &installed, &directory, &listing).is_err(), "{name} must be refused");
    assert_eq!(fs::read_to_string(installed.join("Contents/marker")).unwrap(), "installed", "{name}");
    assert!(!directory.join(&app_name).exists(), "{name} stages nothing");
  }
}
