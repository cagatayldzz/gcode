//! Installs, enables, and removes extension packages in the application data directory.

use crate::{http, manifest::parse_manifest, Available, ExtensionError, Manifest};
use sha2::{Digest, Sha256};
use std::{
  fs,
  path::{Path, PathBuf},
};

const MANIFEST_NAME: &str = "manifest.json";

/// The file in an extension's folder whose presence means it is disabled.
const DISABLED_MARK: &str = "disabled";

/// An installed extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
  pub manifest: Manifest,
  /// Whether it is switched on. A disabled extension stays installed but does nothing, until it is enabled again.
  pub enabled: bool,
}

/// Where the installed extensions are kept: one folder each, with the manifest in it.
fn extensions_dir() -> PathBuf {
  ws_storage::data_dir().join("extensions")
}

/// The extensions that are installed.
pub fn installed() -> Vec<Installed> {
  installed_in(&extensions_dir())
}

/// The extensions installed in `dir`, by name. A folder with no readable manifest is not an extension and is passed over.
pub fn installed_in(dir: &Path) -> Vec<Installed> {
  let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
  let mut found: Vec<Installed> = entries
    .flatten()
    .filter_map(|entry| {
      let text = fs::read_to_string(entry.path().join(MANIFEST_NAME)).ok()?;
      let manifest = parse_manifest(&text).ok()?;
      // The folder is named by the id; one that is not was not made here.
      let enabled = !entry.path().join(DISABLED_MARK).exists();
      (entry.file_name().to_str() == Some(manifest.id.as_str())).then_some(Installed { manifest, enabled })
    })
    .collect();
  found.sort_by_key(|extension| extension.manifest.name.to_lowercase());
  found
}

/// Downloads the package of `available` (its manifest, then every file the manifest lists), checks it and installs it.
pub fn install(available: &Available) -> Result<Installed, ExtensionError> {
  if available.draft {
    return Err(ExtensionError::new(format!("{} is not available yet.", available.name)));
  }
  let name = available.name.clone();
  let download = |url: &str| -> Result<String, ExtensionError> {
    let (status, body) = ws_activity::timed(
      "http",
      || format!("GET {url} (install an extension)"),
      || http::get(url),
      |result| match result {
        Ok((status, _)) => format!("status {status}"),
        Err(error) => format!("failed: {error}"),
      },
    )?;
    if status != 200 {
      return Err(ExtensionError::new(format!("Could not download {name} (status {status}).")));
    }
    Ok(body)
  };
  let manifest = download(&available.package_url)?;
  // The files sit next to the manifest, in the same folder of the repository.
  let base = available.package_url.rsplit_once('/').map(|(base, _)| base.to_string()).unwrap_or_default();
  install_from(&extensions_dir(), available, &manifest, |path| download(&format!("{base}/{path}")))
}

/// Installs the downloaded manifest `text` of `available` in `dir`. The text must be what the index says (its SHA-256) and say it is the
/// extension the index named; `fetch` gives the text of each file the manifest lists, and each must have the checksum the manifest names.
/// Written as a whole or not at all: a failed file leaves the folder as it was.
pub fn install_from(
  dir: &Path,
  available: &Available,
  text: &str,
  fetch: impl Fn(&str) -> Result<String, ExtensionError>,
) -> Result<Installed, ExtensionError> {
  if available.draft {
    return Err(ExtensionError::new(format!("{} is not available yet.", available.name)));
  }
  if hex(&Sha256::digest(text.as_bytes())) != available.sha256 {
    return Err(ExtensionError::new("The download does not match its published checksum."));
  }
  let manifest = parse_manifest(text)?;
  if manifest.id != available.id {
    return Err(ExtensionError::new("The download is not the extension that was asked for."));
  }
  let mut contents = Vec::new();
  for file in &manifest.files {
    let body = fetch(&file.path)?;
    if hex(&Sha256::digest(body.as_bytes())) != file.sha256 {
      return Err(ExtensionError::new(format!("{} does not match its published checksum.", file.path)));
    }
    contents.push((file.path.clone(), body));
  }
  let folder = dir.join(&manifest.id);
  let staging = dir.join(format!(".{}.part", manifest.id));
  let write = || -> std::io::Result<()> {
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    for (path, body) in &contents {
      let target = staging.join(path);
      if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
      }
      fs::write(target, body)?;
    }
    fs::write(staging.join(MANIFEST_NAME), text)?;
    // An update keeps whether the extension was switched off only until it is installed again: a fresh install is switched on.
    let _ = fs::remove_dir_all(&folder);
    fs::rename(&staging, &folder)
  };
  write().map_err(|error| {
    let _ = fs::remove_dir_all(&staging);
    ExtensionError::new(format!("Could not save {}: {error}", manifest.name))
  })?;
  Ok(Installed { manifest, enabled: true })
}

/// The source of the script of the installed extension `id`, read from `dir` and checked against the checksum its manifest names, so a
/// file changed on disk after it was installed is not run.
pub fn script_source_in(dir: &Path, manifest: &Manifest) -> Result<String, ExtensionError> {
  let main = manifest.main.as_ref().ok_or_else(|| ExtensionError::new("This extension has no script."))?;
  let file = manifest.files.iter().find(|file| &file.path == main).ok_or_else(|| ExtensionError::new("The script is not listed in the manifest."))?;
  let source =
    fs::read_to_string(dir.join(&manifest.id).join(main)).map_err(|error| ExtensionError::new(format!("Could not read {main}: {error}")))?;
  if hex(&Sha256::digest(source.as_bytes())) != file.sha256 {
    return Err(ExtensionError::new(format!("{main} was changed after {} was installed. Install it again.", manifest.name)));
  }
  Ok(source)
}

/// The script of an installed extension.
pub fn script_source(manifest: &Manifest) -> Result<String, ExtensionError> {
  script_source_in(&extensions_dir(), manifest)
}

/// Switches an installed extension on or off.
pub fn set_enabled(id: &str, enabled: bool) -> Result<(), ExtensionError> {
  set_enabled_in(&extensions_dir(), id, enabled)
}

/// Switches the extension `id` of `dir` on or off; the manifest stays where it is.
pub fn set_enabled_in(dir: &Path, id: &str, enabled: bool) -> Result<(), ExtensionError> {
  if !crate::index::is_plain_id(id) || !dir.join(id).join(MANIFEST_NAME).is_file() {
    return Err(ExtensionError::new("That extension is not installed."));
  }
  let mark = dir.join(id).join(DISABLED_MARK);
  let result = if enabled {
    fs::remove_file(&mark).or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
  } else {
    fs::write(&mark, "")
  };
  result.map_err(|error| ExtensionError::new(format!("Could not change the extension: {error}")))
}

/// Removes an installed extension.
pub fn uninstall(id: &str) -> Result<(), ExtensionError> {
  uninstall_in(&extensions_dir(), id)
}

/// Removes the extension `id` from `dir`. An id that is not plain names no folder of ours.
pub fn uninstall_in(dir: &Path, id: &str) -> Result<(), ExtensionError> {
  if !crate::index::is_plain_id(id) {
    return Err(ExtensionError::new("That is not an extension."));
  }
  match fs::remove_dir_all(dir.join(id)) {
    Ok(()) => Ok(()),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(error) => Err(ExtensionError::new(format!("Could not remove the extension: {error}"))),
  }
}

/// Encode a package digest in the same lowercase format used by the registry.
fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
