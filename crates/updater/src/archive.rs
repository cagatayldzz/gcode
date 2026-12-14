//! Checks what a downloaded update archive contains before it is unpacked and after, so a malformed or hostile archive cannot write
//! outside its extraction folder or leave anything but the app behind.

use crate::UpdateError;
use std::{
  fs,
  path::{Component, Path, PathBuf},
};

/// Refuses an archive listing (one member name a line, as `unzip -Z1` prints it) that has a member outside the app bundle `app`:
/// an absolute path, a `..` step, a backslash, or any file that is not inside `<app>/`. A listing with no members is refused too.
pub fn check_members(listing: &str, app: &str) -> Result<(), UpdateError> {
  let mut any = false;
  for member in listing.lines().map(str::trim_end).filter(|member| !member.is_empty()) {
    any = true;
    let path = Path::new(member);
    // `\` is a separator for some unzip tools and Windows; it has no place in a macOS bundle's member names.
    let escapes =
      path.is_absolute() || member.contains('\\') || path.components().any(|part| matches!(part, Component::ParentDir | Component::Prefix(_)));
    if escapes {
      return Err(UpdateError::new(format!("The download has an unsafe entry ({member}).")));
    }
    // Only the app itself is expected: every member is the bundle folder or lies under it. The `__MACOSX` folder is what the release's
    // `ditto --sequesterRsrc` puts the extended attributes in; `ditto -x` folds it back into the files and leaves no such folder.
    let inside = path.components().next().is_some_and(|first| first.as_os_str() == app || first.as_os_str() == "__MACOSX");
    if !inside {
      return Err(UpdateError::new(format!("The download has an unexpected entry ({member}); only {app} is expected.")));
    }
  }
  if any {
    Ok(())
  } else {
    Err(UpdateError::new("The download is empty."))
  }
}

/// Refuses an extraction folder that holds anything besides the app bundle `app`, or an app with a symbolic link that leaves the
/// bundle (an absolute target, or a relative one that climbs out of it). Links inside the bundle, such as the `Versions/Current` of a
/// framework, are normal and stay.
pub fn check_extracted(root: &Path, app: &str) -> Result<(), UpdateError> {
  let unreadable = |error: std::io::Error| UpdateError::new(format!("Could not inspect the download: {error}"));
  for entry in fs::read_dir(root).map_err(unreadable)? {
    let name = entry.map_err(unreadable)?.file_name();
    if name != app {
      return Err(UpdateError::new(format!("The download has an unexpected entry ({}); only {app} is expected.", name.to_string_lossy())));
    }
  }
  check_links(&root.join(app), &root.join(app))
}

/// Walks `folder` and checks every symbolic link under it against the bundle `bundle`.
fn check_links(folder: &Path, bundle: &Path) -> Result<(), UpdateError> {
  let unreadable = |error: std::io::Error| UpdateError::new(format!("Could not inspect the download: {error}"));
  for entry in fs::read_dir(folder).map_err(unreadable)? {
    let path = entry.map_err(unreadable)?.path();
    let kind = fs::symlink_metadata(&path).map_err(unreadable)?.file_type();
    if kind.is_symlink() {
      let target = fs::read_link(&path).map_err(unreadable)?;
      if !stays_inside(path.parent().unwrap_or(bundle), &target, bundle) {
        let shown = path.strip_prefix(bundle).unwrap_or(&path).display();
        return Err(UpdateError::new(format!("The download has a link that leaves the app ({shown}).")));
      }
    } else if kind.is_dir() {
      check_links(&path, bundle)?;
    }
  }
  Ok(())
}

/// Whether a link found in `parent` that points at `target` ends up inside `bundle`, worked out from the names alone (the target
/// may not exist yet, and following it could itself leave the bundle).
fn stays_inside(parent: &Path, target: &Path, bundle: &Path) -> bool {
  if target.is_absolute() {
    return false;
  }
  let mut resolved: PathBuf = parent.to_path_buf();
  for part in target.components() {
    match part {
      Component::ParentDir => {
        if !resolved.pop() {
          return false;
        }
      }
      Component::Normal(name) => resolved.push(name),
      Component::CurDir => {}
      _ => return false,
    }
  }
  resolved.starts_with(bundle)
}
