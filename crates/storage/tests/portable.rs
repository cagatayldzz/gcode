//! A copy with a data folder beside its executable keeps its data there.

/// Only a folder beside the executable makes the copy portable.
#[test]
fn a_data_folder_beside_the_executable_makes_the_copy_portable() {
  let directory = tempfile::tempdir().unwrap();
  let executable = directory.path().join("app.exe");
  assert_eq!(ws_storage::portable_data_dir(&executable), None);
  let data = directory.path().join("data");
  std::fs::write(&data, "").unwrap();
  assert_eq!(ws_storage::portable_data_dir(&executable), None);
  std::fs::remove_file(&data).unwrap();
  std::fs::create_dir(&data).unwrap();
  assert_eq!(ws_storage::portable_data_dir(&executable), Some(data));
}
