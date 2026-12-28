//! A phone's save replaces only what the phone has seen, keeps how a file is written and leaves the version it replaced behind.

use serde_json::Value;
use std::{fs, path::Path};
use ws_remote::{buffer, save, version, versions, BrowseError, Desktop, Edit, Encoding, Eol, SaveError, EDIT_LIMIT, PAGE};
use ws_storage::{LineEndings, LocalHistory};

/// The desktop with nothing open.
fn desktop() -> Desktop {
  Desktop::default()
}

/// The save a phone sends after reading `read`.
fn edit(read: &Value, text: &str) -> Edit {
  let field = |name: &str| serde_json::from_value(read[name].clone()).unwrap();
  Edit {
    base: read["revision"].as_str().map(str::to_string),
    unsaved: None,
    encoding: field("encoding"),
    eol: serde_json::from_value(read["eol"].clone()).unwrap(),
    text: text.into(),
  }
}

/// The revision check refuses a stale save and answers a repeated one as done.
#[test]
fn saves_only_over_what_was_seen() {
  let root = tempfile::tempdir().unwrap();
  let profile = tempfile::tempdir().unwrap();
  let history = LocalHistory::new(profile.path());
  let path = root.path().join("a.txt");
  fs::write(&path, "one\n").unwrap();
  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  fs::write(&path, "desktop\n").unwrap();

  let refused = save(root.path(), "a.txt", &edit(&read, "phone\n"), &desktop(), Some(&history)).unwrap();
  assert_eq!(refused["saved"], false);
  assert_eq!(refused["current"]["text"], "desktop\n");
  assert_eq!(fs::read_to_string(&path).unwrap(), "desktop\n");

  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  let sent = edit(&read, "phone\n");
  for _ in 0..2 {
    assert_eq!(save(root.path(), "a.txt", &sent, &desktop(), Some(&history)).unwrap()["saved"], true);
  }
  assert_eq!(fs::read_to_string(&path).unwrap(), "phone\n");
  let listed = versions(root.path(), "a.txt", &history).unwrap();
  assert_eq!(listed["versions"].as_array().unwrap().len(), 1);
  let saved = listed["versions"][0]["saved"].as_u64().unwrap();
  assert_eq!(version(root.path(), "a.txt", saved, &history).unwrap()["text"], "desktop\n");
}

/// Unsaved text of the desktop's editor has to be seen before a save goes past it.
#[test]
fn does_not_pass_over_unsaved_desktop_text() {
  let root = tempfile::tempdir().unwrap();
  fs::write(root.path().join("a.txt"), "one\n").unwrap();
  let open = Desktop { unsaved: Some("typing\n".into()), ..Desktop::default() };
  let read = buffer(root.path(), "a.txt", 0, &open).unwrap();
  assert_eq!(read["unsaved"]["text"], "typing\n");

  let mut sent = edit(&read, "phone\n");
  assert_eq!(save(root.path(), "a.txt", &sent, &open, None).unwrap()["saved"], false);
  sent.unsaved = read["unsaved"]["revision"].as_str().map(str::to_string);
  assert_eq!(save(root.path(), "a.txt", &sent, &open, None).unwrap()["saved"], true);
}

/// Encodings and line endings are those the file had, unless the project asks for others.
#[test]
fn keeps_the_encoding_and_line_endings() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("a.txt");
  let wide: Vec<u8> = "\u{feff}a\r\nb\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
  fs::write(&path, &wide).unwrap();
  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  assert_eq!((read["text"].as_str(), read["encoding"].as_str(), read["eol"].as_str()), (Some("a\nb\n"), Some("utf-16le"), Some("crlf")));
  save(root.path(), "a.txt", &edit(&read, "a\nç\n"), &desktop(), None).unwrap();
  let expected: Vec<u8> = "\u{feff}a\r\nç\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
  assert_eq!(fs::read(&path).unwrap(), expected);

  fs::write(&path, b"\xEF\xBB\xBFa\n").unwrap();
  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  assert_eq!(read["encoding"], "utf-8-bom");
  save(root.path(), "a.txt", &edit(&read, "b\n"), &desktop(), None).unwrap();
  assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFb\n");

  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  let forced = Desktop { endings: LineEndings::Crlf, ..Desktop::default() };
  save(root.path(), "a.txt", &edit(&read, "c\n"), &forced, None).unwrap();
  assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFc\r\n");
}

/// A deleted file is a conflict, and is made again only when the phone decides to.
#[test]
fn asks_before_making_a_deleted_file_again() {
  let root = tempfile::tempdir().unwrap();
  let path = root.path().join("a.txt");
  fs::write(&path, "one\n").unwrap();
  let read = buffer(root.path(), "a.txt", 0, &desktop()).unwrap();
  fs::remove_file(&path).unwrap();
  let mut sent = edit(&read, "two\n");
  let refused = save(root.path(), "a.txt", &sent, &desktop(), None).unwrap();
  assert_eq!(refused, serde_json::json!({ "saved": false }));
  assert!(!path.exists());
  sent.base = None;
  assert_eq!(save(root.path(), "a.txt", &sent, &desktop(), None).unwrap()["saved"], true);
  assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
}

/// Nothing is written outside the folder or into Git's data, however the name is spelled.
#[test]
fn writes_only_inside_the_folder() {
  let outside = tempfile::tempdir().unwrap();
  let root = tempfile::tempdir().unwrap();
  fs::create_dir(root.path().join(".git")).unwrap();
  let sent = Edit { base: None, unsaved: None, encoding: Encoding::Utf8, eol: Eol::Lf, text: "x".into() };
  #[cfg(unix)]
  std::os::unix::fs::symlink(outside.path().join("new"), root.path().join("link")).unwrap();
  for name in ["../escape", ".git/config", ".GIT/config", "link"] {
    assert!(matches!(save(root.path(), name, &sent, &desktop(), None), Err(SaveError::Browse(BrowseError::Missing))), "{name}");
  }
  assert!(!Path::new(&outside.path().join("new")).exists());
}

/// A large file is read in pages of whole lines, and bytes and pictures are sent as such.
#[test]
fn pages_large_files_and_sends_bytes() {
  let root = tempfile::tempdir().unwrap();
  let line = "0123456789 é\n";
  let large = line.repeat(EDIT_LIMIT as usize / line.len() + 10);
  fs::write(root.path().join("large.txt"), &large).unwrap();
  let first = buffer(root.path(), "large.txt", 0, &desktop()).unwrap();
  assert_eq!(first["editable"], false);
  let mut joined = String::new();
  for page in 0..first["pages"].as_u64().unwrap() {
    let text = buffer(root.path(), "large.txt", page, &desktop()).unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.len() as u64 <= PAGE * 2 && text.ends_with('\n'));
    joined.push_str(&text);
  }
  assert_eq!(joined, large);

  fs::write(root.path().join("a.bin"), [0, 1, 2]).unwrap();
  assert_eq!(buffer(root.path(), "a.bin", 0, &desktop()).unwrap()["kind"], "binary");
  fs::write(root.path().join("a.png"), [0, 1, 2]).unwrap();
  assert_eq!(buffer(root.path(), "a.png", 0, &desktop()).unwrap()["kind"], "image");
}
