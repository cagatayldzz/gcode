//! Files a phone sends in pieces: resuming, sending a piece twice, what is refused, claiming them for a message and leaving
//! nothing behind.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{fs, path::Path};
use ws_remote::{
  append_upload, begin_upload, cancel_upload, claim_uploads, clear_uploads, referenced_files, Method, CAPABILITIES, UPLOAD_CHUNK, UPLOAD_LIMIT,
};

/// Sends every piece of `bytes` from `from` on.
fn send(folder: &Path, upload: &str, bytes: &[u8], from: usize) -> Result<(), String> {
  for (at, piece) in bytes[from..].chunks(UPLOAD_CHUNK).enumerate() {
    append_upload(folder, upload, (from + at * UPLOAD_CHUNK) as u64, &STANDARD.encode(piece))?;
  }
  Ok(())
}

/// A picture of a few megabytes, above the longest line that is read, arrives in pieces and goes on after a cut.
#[test]
fn a_large_picture_resumes_and_is_claimed_under_a_fitting_name() {
  let dir = tempfile::tempdir().unwrap();
  let (uploads, attachments) = (dir.path().join("uploads"), dir.path().join("attachments"));
  let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
  picture.resize(5 * 1024 * 1024, 7);
  let size = picture.len() as u64;

  assert_eq!(begin_upload(&uploads, "one", "shot.heic", size).unwrap()["offset"], 0);
  let first = STANDARD.encode(&picture[..UPLOAD_CHUNK]);
  append_upload(&uploads, "one", 0, &first).unwrap();
  // The same piece again, as after a lost answer, is written once.
  assert_eq!(append_upload(&uploads, "one", 0, &first).unwrap()["offset"], UPLOAD_CHUNK);
  // A piece that would leave a gap is refused.
  assert!(append_upload(&uploads, "one", size - 1, &STANDARD.encode([1])).is_err());
  assert!(claim_uploads(&uploads, &["one".into()], &attachments).unwrap_err().contains("not arrived"));
  assert_eq!(begin_upload(&uploads, "one", "shot.heic", size).unwrap()["offset"], UPLOAD_CHUNK);
  send(&uploads, "one", &picture, UPLOAD_CHUNK).unwrap();

  // A refused message gives the upload back.
  claim_uploads(&uploads, &["one".into()], &attachments).unwrap().undo();
  assert_eq!(fs::read_dir(&attachments).unwrap().count(), 0);
  let claimed = claim_uploads(&uploads, &["one".into(), "one".into()], &attachments).unwrap();
  assert_eq!(claimed.files.len(), 1);
  let file = claimed.files[0].clone();
  assert!(file.to_string_lossy().ends_with("-shot.png"), "{file:?}");
  claimed.keep();
  assert_eq!(fs::read(file).unwrap(), picture);
  assert_eq!(fs::read_dir(&uploads).unwrap().count(), 0);
}

/// Cancelling and restarting the service leave nothing; size, type, id and name are checked.
#[test]
fn uploads_are_bounded_checked_and_removable() {
  let dir = tempfile::tempdir().unwrap();
  let uploads = dir.path().join("uploads");
  assert!(begin_upload(&uploads, "big", "a.txt", UPLOAD_LIMIT + 1).is_err());
  assert!(begin_upload(&uploads, "none", "a.txt", 0).is_err());
  assert!(begin_upload(&uploads, "../out", "a.txt", 1).is_err());

  begin_upload(&uploads, "binary", "a.bin", 4).unwrap();
  assert!(send(&uploads, "binary", &[0, 1, 2, 3], 0).unwrap_err().contains("Only pictures"));
  assert!(!uploads.join("binary").exists());

  begin_upload(&uploads, "half", "../../\"notes\".txt", 10).unwrap();
  send(&uploads, "half", b"half", 0).unwrap();
  cancel_upload(&uploads, "half").unwrap();
  cancel_upload(&uploads, "half").unwrap();
  assert!(!uploads.join("half").exists());
  assert!(append_upload(&uploads, "half", 4, &STANDARD.encode("x")).is_err());

  begin_upload(&uploads, "text", "../.hidden \"name\".txt", 2).unwrap();
  send(&uploads, "text", b"hi", 0).unwrap();
  let claimed = claim_uploads(&uploads, &["text".into()], &dir.path().join("attachments")).unwrap();
  let name = claimed.files[0].file_name().unwrap().to_string_lossy().into_owned();
  assert!(name.ends_with("-hidden name.txt"), "{name}");
  claimed.keep();

  begin_upload(&uploads, "left", "a.txt", 2).unwrap();
  clear_uploads(&uploads);
  assert!(!uploads.exists());
}

/// Only files inside the folder can be named, and not Git's own.
#[test]
fn project_references_stay_inside_the_folder() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().join("project");
  fs::create_dir_all(root.join(".git")).unwrap();
  fs::create_dir_all(root.join("src")).unwrap();
  fs::write(root.join("src/a.rs"), "a").unwrap();
  fs::write(root.join(".git/config"), "secret").unwrap();
  fs::write(dir.path().join("outside"), "no").unwrap();

  assert_eq!(referenced_files(&root, &["src/a.rs".into()]).unwrap(), [root.join("src/a.rs")]);
  for refused in ["../outside", ".git/config", "src", "missing"] {
    assert!(referenced_files(&root, &[refused.into()]).is_err(), "{refused}");
  }
}

/// The requests as the phone writes them are read, and listed so that it offers them.
#[test]
fn reads_the_requests_of_an_upload() {
  for line in [
    r#"{"method":"upload_begin","upload":"a","name":"b.png","size":3}"#,
    r#"{"method":"upload_chunk","upload":"a","offset":0,"data":"eA=="}"#,
    r#"{"method":"upload_cancel","upload":"a"}"#,
    r#"{"method":"submit","thread":"t","text":"","uploads":["a"]}"#,
    r#"{"method":"submit","project":"p","text":"x","references":["src/a.rs"],"choice":{"assistant":"claude"}}"#,
  ] {
    let request: serde_json::Value = serde_json::from_str(line).unwrap();
    let method = request["method"].as_str().unwrap();
    assert!(CAPABILITIES.contains(&method), "{method}");
    assert!(serde_json::from_value::<Method>(request.clone()).is_ok(), "{line}");
  }
}

// A phone is sent the pictures of the conversation's folder and of the attachments, and nothing else.
#[test]
fn an_attached_picture_is_read_only_from_the_allowed_folders() {
  let scratch = tempfile::tempdir().unwrap();
  let (root, attachments) = (scratch.path().join("project"), scratch.path().join("attachments"));
  std::fs::create_dir_all(&root).unwrap();
  std::fs::create_dir_all(&attachments).unwrap();
  let picture = attachments.join("shot.png");
  std::fs::write(&picture, b"\x89PNG\r\n\x1a\nrest").unwrap();
  std::fs::write(root.join("notes.png"), "not a picture").unwrap();
  std::fs::write(scratch.path().join("outside.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();

  assert!(ws_remote::read_picture(&root, &attachments, picture.to_str().unwrap()).unwrap()["image"].is_string());
  assert!(ws_remote::read_picture(&root, &attachments, "notes.png").is_err());
  assert!(ws_remote::read_picture(&root, &attachments, "../outside.png").is_err());
}
