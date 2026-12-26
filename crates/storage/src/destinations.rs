//! Folders that a cloud service keeps in step, offered as places for backups, and the check that a folder can be written to. Looking
//! inside such a folder is what makes macOS ask for permission, so that happens only for the one the person chose.

use std::{
  fs, io,
  path::{Path, PathBuf},
};

/// A service whose folder was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CloudService {
  ICloud,
  GoogleDrive,
  Dropbox,
  OneDrive,
}

/// The folder of a service on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudFolder {
  pub service: CloudService,
  pub path: PathBuf,
}

/// The services with a folder below `home`, one folder each.
pub fn cloud_folders(home: &Path) -> Vec<CloudFolder> {
  let mut found = Vec::new();
  let icloud = home.join("Library/Mobile Documents/com~apple~CloudDocs");
  if icloud.is_dir() {
    found.push(CloudFolder { service: CloudService::ICloud, path: icloud });
  }
  // Each account of a service has a folder named after the service, then the account.
  let providers = fs::read_dir(home.join("Library/CloudStorage")).into_iter().flatten().flatten();
  for path in providers.map(|entry| entry.path()) {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let service = [("GoogleDrive", CloudService::GoogleDrive), ("Dropbox", CloudService::Dropbox), ("OneDrive", CloudService::OneDrive)]
      .into_iter()
      .find(|(prefix, _)| name.starts_with(prefix));
    if let Some((_, service)) = service {
      found.push(CloudFolder { service, path });
    }
  }
  // Dropbox before it moved below Library.
  let old = home.join("Dropbox");
  if old.is_dir() && found.iter().all(|folder| folder.service != CloudService::Dropbox) {
    found.push(CloudFolder { service: CloudService::Dropbox, path: old });
  }
  found.sort_by(|left, right| (left.service, &left.path).cmp(&(right.service, &right.path)));
  found.dedup_by_key(|folder| folder.service);
  found
}

/// Writes and removes a small file, which is the only sure way to know that backups can go there.
pub fn check_writable(folder: &Path) -> io::Result<()> {
  let probe = folder.join(format!(".write-check-{}", std::process::id()));
  fs::write(&probe, b"check")?;
  fs::remove_file(probe)
}

/// Makes the folder for backups inside a service's folder and checks that it can be written to.
pub fn prepare_cloud_destination(cloud: &CloudFolder) -> io::Result<PathBuf> {
  let mut root = cloud.path.clone();
  // Google Drive's own folder takes no files: they go into the drive inside it, whose name follows the account's language.
  if cloud.service == CloudService::GoogleDrive {
    let mut drives: Vec<PathBuf> = fs::read_dir(&root)?
      .collect::<io::Result<Vec<_>>>()?
      .into_iter()
      .map(|entry| entry.path())
      .filter(|path| path.is_dir() && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')))
      .collect();
    drives.sort_by_key(|path| (!path.ends_with("My Drive"), path.clone()));
    root = drives.into_iter().next().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Google Drive has no drive folder yet"))?;
  }
  let folder = root.join(format!("{} Backups", ws_product::NAME));
  fs::create_dir_all(&folder)?;
  check_writable(&folder)?;
  Ok(folder)
}
