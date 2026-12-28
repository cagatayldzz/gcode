//! The rules for what a phone may add to the project list: only into approved folders, only from addresses that run nothing,
//! and only repositories that really are inside those folders.

use std::{fs, path::PathBuf};
use ws_remote::{approved_folders, clone_source, destination, importable, save_approved_folders, Method, ProjectRefusal};

/// Only a folder the user approved is a destination, and only by its own name.
#[test]
fn takes_approved_folders_only() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("folders.json");
  assert!(approved_folders(&file).is_empty());
  let approved = dir.path().join("work");
  fs::create_dir(&approved).unwrap();
  save_approved_folders(&file, std::slice::from_ref(&approved)).unwrap();
  let folders = approved_folders(&file);
  assert_eq!(destination(&folders, approved.to_str().unwrap()), Ok(approved.clone()));
  for named in [dir.path().to_path_buf(), approved.join("inside"), approved.join("..")] {
    assert_eq!(destination(&folders, named.to_str().unwrap()), Err(ProjectRefusal::Destination), "{}", named.display());
  }
}

/// Addresses of other computers pass; helpers, options, `file://` and folders the phone cannot read do not.
#[test]
fn refuses_addresses_that_run_or_reach_too_far() {
  let dir = tempfile::tempdir().unwrap();
  let readable = dir.path().join("work");
  let fixture = readable.join("fixture");
  let outside = dir.path().join("private");
  fs::create_dir_all(&fixture).unwrap();
  fs::create_dir(&outside).unwrap();
  let roots = [readable.clone()];
  for address in ["https://example.com/team/app.git", "ssh://git@example.com/app", "git@example.com:team/app.git"] {
    assert_eq!(clone_source(address, &roots).map(|(_, name)| name), Ok("app".to_string()), "{address}");
  }
  assert_eq!(clone_source(fixture.to_str().unwrap(), &roots).map(|(_, name)| name), Ok("fixture".to_string()));
  let climbed = readable.join("../private");
  for address in [
    "",
    "--upload-pack=touch/x",
    "ext::sh -c touch% /tmp/x",
    "file:///etc/app",
    "https://example.com/..",
    "relative/app",
    outside.to_str().unwrap(),
    climbed.to_str().unwrap(),
  ] {
    assert_eq!(clone_source(address, &roots), Err(ProjectRefusal::Address), "{address}");
  }
}

/// Import offers the unlisted repositories directly inside approved folders, and no link that leads out of them.
#[test]
fn offers_unlisted_repositories_inside_approved_folders() {
  let dir = tempfile::tempdir().unwrap();
  let approved = dir.path().join("work");
  for folder in ["work/new/.git", "work/known/.git", "work/plain", "elsewhere/.git"] {
    fs::create_dir_all(dir.path().join(folder)).unwrap();
  }
  #[cfg(unix)]
  std::os::unix::fs::symlink(dir.path().join("elsewhere"), approved.join("link")).unwrap();
  let listed: [PathBuf; 1] = [approved.join("known")];
  assert_eq!(importable(std::slice::from_ref(&approved), &listed), vec![approved.join("new")]);
}

/// The requests the phone is tested to write are the ones the computer reads.
#[test]
fn reads_the_phone_s_requests() {
  let fixture: serde_json::Value = serde_json::from_str(include_str!("fixtures/projects.json")).unwrap();
  for request in fixture["requests"].as_array().unwrap() {
    let mut request = request.as_object().unwrap().clone();
    request.remove("id");
    assert!(serde_json::from_value::<Method>(request.clone().into()).is_ok(), "{request:?}");
  }
}
