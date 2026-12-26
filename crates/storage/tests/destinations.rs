//! Which cloud folders are offered for backups, and where the backups go inside them.

use std::fs;
use ws_storage::{cloud_folders, prepare_cloud_destination, CloudService};

#[test]
fn each_service_is_offered_once_and_gets_a_folder_for_backups() {
  let home = tempfile::tempdir().unwrap();
  let home = home.path();
  assert!(cloud_folders(home).is_empty());
  for folder in ["Library/CloudStorage/GoogleDrive-a/My Drive", "Library/CloudStorage/GoogleDrive-b", "Library/CloudStorage/Other", "Dropbox"] {
    fs::create_dir_all(home.join(folder)).unwrap();
  }
  let found = cloud_folders(home);
  assert_eq!(found.iter().map(|folder| folder.service).collect::<Vec<_>>(), [CloudService::GoogleDrive, CloudService::Dropbox]);
  let made = prepare_cloud_destination(&found[0]).unwrap();
  assert!(made.is_dir() && made.parent().unwrap().ends_with("GoogleDrive-a/My Drive"), "{made:?}");
  assert_eq!(fs::read_dir(made).unwrap().count(), 0, "the check leaves no file");
}
