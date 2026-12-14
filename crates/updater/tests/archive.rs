//! Malformed and hostile update archives: members outside the app, extra files, and links that leave the bundle.

use std::{fs, os::unix::fs::symlink, path::PathBuf};
use ws_updater::archive::{check_extracted, check_members};

/// A fresh temporary folder named for the test.
fn folder(name: &str) -> PathBuf {
  let path = std::env::temp_dir().join(format!("ws-updater-archive-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&path);
  fs::create_dir_all(&path).unwrap();
  path
}

/// A listing with only the app's own members is accepted.
#[test]
fn an_archive_with_only_the_app_is_accepted() {
  assert!(check_members("App.app/\nApp.app/Contents/Info.plist\nApp.app/Contents/MacOS/app\n", "App.app").is_ok());
  // The release is zipped with `--sequesterRsrc`, which adds the extended attributes under `__MACOSX/`.
  assert!(check_members("App.app/\n__MACOSX/App.app/._Info.plist\n", "App.app").is_ok());
}

/// Absolute paths, `..` steps and backslashes are refused, wherever they are in the member name.
#[test]
fn members_that_climb_out_or_start_at_the_root_are_refused() {
  for member in ["/etc/passwd", "../evil", "App.app/../../evil", "App.app/Contents\\..\\evil"] {
    let error = check_members(&format!("App.app/\n{member}\n"), "App.app").unwrap_err();
    assert!(error.to_string().contains("unsafe entry"), "{member}: {error}");
  }
}

/// A file next to the app, or in a folder that only looks like it, is not expected.
#[test]
fn members_outside_the_app_are_refused() {
  for member in ["evil.sh", "App.app.evil/run"] {
    let error = check_members(&format!("App.app/\n{member}\n"), "App.app").unwrap_err();
    assert!(error.to_string().contains("unexpected entry"), "{member}: {error}");
  }
}

/// An archive with nothing in it is a malformed download.
#[test]
fn an_empty_archive_is_refused() {
  assert!(check_members("\n", "App.app").unwrap_err().to_string().contains("empty"));
}

/// An unpacked folder with something besides the app is refused.
#[test]
fn an_extraction_folder_with_extra_files_is_refused() {
  let root = folder("extra");
  fs::create_dir_all(root.join("App.app/Contents")).unwrap();
  fs::write(root.join("notes.txt"), "x").unwrap();

  assert!(check_extracted(&root, "App.app").unwrap_err().to_string().contains("notes.txt"));
  fs::remove_dir_all(root).unwrap();
}

/// Links that stay inside the bundle (a framework's `Versions/Current`) are kept; ones to an absolute path or out of the bundle are not.
#[test]
fn links_are_kept_inside_the_bundle_and_refused_outside_it() {
  let root = folder("links");
  let frameworks = root.join("App.app/Contents/Frameworks/X.framework");
  fs::create_dir_all(frameworks.join("Versions/A")).unwrap();
  symlink("A", frameworks.join("Versions/Current")).unwrap();
  symlink("Versions/Current/X", frameworks.join("X")).unwrap();
  assert!(check_extracted(&root, "App.app").is_ok());

  symlink("../../../../../outside", frameworks.join("climb")).unwrap();
  assert!(check_extracted(&root, "App.app").unwrap_err().to_string().contains("climb"));
  fs::remove_file(frameworks.join("climb")).unwrap();

  symlink("/etc/passwd", frameworks.join("absolute")).unwrap();
  assert!(check_extracted(&root, "App.app").unwrap_err().to_string().contains("absolute"));
  fs::remove_dir_all(root).unwrap();
}
