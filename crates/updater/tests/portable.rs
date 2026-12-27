//! The update of Linux and Windows: the signed checksum list, the archive, the swap, the watch of the new version and the way back.

use std::{cell::Cell, fs, path::Path, time::Duration};
use ws_updater::{
  check_listing, generate_key, platform_of, previous_executable, roll_back, sign, started_well, swap, verify_portable, verify_signature, Release,
};

/// Each system and processor has its own archive, and there is none for the others.
#[test]
fn the_archive_matches_the_system() {
  assert_eq!(platform_of("macos", "aarch64"), Some("macos-arm64"));
  assert_eq!(platform_of("linux", "x86_64"), Some("linux-x86_64"));
  assert_eq!(platform_of("linux", "aarch64"), Some("linux-aarch64"));
  assert_eq!(platform_of("windows", "x86_64"), Some("windows-x86_64"));
  assert_eq!(platform_of("macos", "x86_64"), None);
  assert_eq!(platform_of("windows", "aarch64"), None);
}

/// Only the publisher's key over exactly these bytes passes.
#[test]
fn a_signature_covers_the_bytes_and_the_key() {
  let (private, public) = generate_key().unwrap();
  let (signature, derived) = sign(&private, b"checksums").unwrap();
  assert_eq!(derived, public);
  assert!(verify_signature(&public, b"checksums", &signature).is_ok());
  assert!(verify_signature(&public, b"checksums!", &signature).is_err());
  assert!(verify_signature(&generate_key().unwrap().1, b"checksums", &signature).is_err());
  assert!(verify_signature(&public, b"checksums", "not base64").is_err());
}

/// A release whose archive holds the product's folder, written into `directory`; returns it with its checksum list.
#[cfg(unix)]
fn release_in(directory: &Path, source: &Path, member: &str) -> (Release, String) {
  let name = format!("{}-desktop-v2.0.0-linux-x86_64.tar.gz", ws_product::NAME);
  let folder = source.join(member);
  fs::create_dir_all(&folder).unwrap();
  fs::write(folder.join(ws_product::NAME), "new executable").unwrap();
  let status = std::process::Command::new("tar").arg("-czf").arg(directory.join(&name)).arg("-C").arg(source).arg(member).status().unwrap();
  assert!(status.success());
  let hashed = std::process::Command::new(if cfg!(target_os = "macos") { "shasum" } else { "sha256sum" })
    .args(if cfg!(target_os = "macos") { &["-a", "256"][..] } else { &[][..] })
    .arg(directory.join(&name))
    .output()
    .unwrap();
  let hash = String::from_utf8_lossy(&hashed.stdout).split_whitespace().next().unwrap().to_owned();
  let release = Release {
    version: "2.0.0".into(),
    tag: "desktop-v2.0.0".into(),
    notes: String::new(),
    page_url: String::new(),
    archive_url: String::new(),
    checksums_url: String::new(),
    signature_url: None,
    archive_name: name.clone(),
  };
  (release, format!("{hash}  {name}\n"))
}

/// A signed, matching archive is staged; an unsigned list, a changed or cut-off download and a foreign layout are refused.
#[cfg(unix)]
#[test]
fn only_a_signed_complete_archive_is_staged() {
  let temp = tempfile::tempdir().unwrap();
  let (private, public) = generate_key().unwrap();
  let attempt = |name: &str, member: &str, damage: &dyn Fn(&Path), signer: &str| {
    let directory = temp.path().join(name);
    fs::create_dir(&directory).unwrap();
    let (release, listing) = release_in(&directory, &temp.path().join(format!("{name}-source")), member);
    damage(&directory.join(&release.archive_name));
    let (signature, _) = sign(signer, listing.as_bytes()).unwrap();
    verify_portable(&release, &directory, &listing, &signature, &public)
  };

  let staged = attempt("good", ws_product::NAME, &|_| {}, &private).unwrap();
  assert_eq!(fs::read_to_string(staged.app.join(ws_product::NAME)).unwrap(), "new executable");
  assert!(attempt("stranger", ws_product::NAME, &|_| {}, &generate_key().unwrap().0).is_err());
  let cut = |path: &Path| {
    let bytes = fs::read(path).unwrap();
    fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
  };
  assert!(attempt("interrupted", ws_product::NAME, &cut, &private).is_err(), "a download that stopped half way");
  assert!(attempt("layout", "something-else", &|_| {}, &private).is_err());
}

/// The swap keeps the replaced executable, and a missing replacement leaves the installed one in place.
#[test]
fn a_failed_swap_keeps_the_installed_executable() {
  let temp = tempfile::tempdir().unwrap();
  let current = temp.path().join("app");
  let replacement = temp.path().join("new");
  fs::write(&current, "old").unwrap();
  let previous = previous_executable(&current);
  assert!(swap(&current, &replacement, &previous).is_err());
  assert_eq!(fs::read_to_string(&current).unwrap(), "old");
  fs::write(&replacement, "new").unwrap();
  swap(&current, &replacement, &previous).unwrap();
  assert_eq!(fs::read_to_string(&current).unwrap(), "new");
  assert_eq!(fs::read_to_string(&previous).unwrap(), "old");
}

/// A version that fails to start is replaced by the previous one and remembered.
#[test]
fn a_failed_version_is_rolled_back_and_remembered() {
  let temp = tempfile::tempdir().unwrap();
  let current = temp.path().join("app");
  let marker = temp.path().join("launching");
  fs::write(&current, "broken").unwrap();
  fs::write(previous_executable(&current), "good").unwrap();
  roll_back(&current, &previous_executable(&current), &marker, "2.0.0").unwrap();
  assert_eq!(fs::read_to_string(&current).unwrap(), "good");
  assert_eq!(ws_updater::failed_version(&marker).as_deref(), Some("2.0.0"));
  assert!(roll_back(&current, &temp.path().join("none"), &marker, "2.0.0").is_err());
  assert_eq!(fs::read_to_string(&current).unwrap(), "good");
}

/// The watch: the marker appearing and going means it works; a crash, silence or a hang means it does not.
#[test]
fn the_watch_tells_a_working_start_from_a_failed_one() {
  let temp = tempfile::tempdir().unwrap();
  let marker = temp.path().join("launching");
  let limit = Duration::from_millis(900);
  let polls = Cell::new(0);
  fs::write(&marker, "").unwrap();
  let works = started_well(
    || {
      polls.set(polls.get() + 1);
      fs::remove_file(&marker).unwrap();
      true
    },
    &marker,
    limit,
  );
  assert!(works);
  fs::write(&marker, "").unwrap();
  assert!(!started_well(|| false, &marker, limit), "crashed while starting");
  assert!(!started_well(|| true, &marker, limit), "never finished starting");
  fs::remove_file(&marker).unwrap();
  assert!(!started_well(|| false, &marker, limit), "never started");
}

/// A build with the publisher's key takes only a list signed with it, whichever system it runs on.
#[test]
fn an_unsigned_or_altered_checksum_list_is_refused() {
  let (private, public) = generate_key().unwrap();
  let (signature, _) = sign(&private, b"listing").unwrap();
  assert!(check_listing(Some(&public), b"listing", Some(&signature)).is_ok());
  assert!(check_listing(Some(&public), b"listing", None).is_err(), "unsigned");
  assert!(check_listing(Some(&public), b"listing altered", Some(&signature)).is_err(), "altered");
  assert!(check_listing(Some(&generate_key().unwrap().1), b"listing", Some(&signature)).is_err(), "another key");
}
