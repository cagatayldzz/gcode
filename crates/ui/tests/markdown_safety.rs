//! Checks which links and images a Markdown preview may follow.

use ws_ui::markdown_safety::{is_safe_link, local_image, reply_file_path, reply_image};

#[test]
fn only_web_and_mail_links_are_opened() {
  assert!(is_safe_link("https://example.com"));
  assert!(is_safe_link(" HTTP://example.com"));
  assert!(is_safe_link("mailto:a@example.com"));
  for url in ["file:///etc/passwd", "javascript:alert(1)", "vscode://x", "../other.md", "#section", "", "é"] {
    assert!(!is_safe_link(url), "{url}");
  }
}

/// Assistant links can name artifacts outside the project, including paths with spaces and parentheses.
#[test]
fn replies_resolve_local_download_links() {
  let dir = tempfile::tempdir().unwrap();
  let folder = dir.path().join("project");
  let name = "Clip (04m25s-04m41s).mp3";
  let path = dir.path().join(name);
  assert_eq!(reply_file_path(&folder, path.to_str().unwrap()), Some(path.clone()));
  assert_eq!(reply_file_path(&folder, "Clip%20%2804m25s-04m41s%29.mp3"), Some(folder.join(name)));
  #[cfg(unix)]
  assert_eq!(reply_file_path(&folder, &format!("file://{}", path.display())), Some(path));

  // Schemes, fragments and network locations never reach the local save dialog.
  for uri in [
    "https://example.com/clip.mp3",
    "mailto:a@example.com",
    "javascript:alert(1)",
    "file://server/clip.mp3",
    "//server/clip.mp3",
    "%2f%2fserver/clip.mp3",
    "#notes",
    "",
    "%00",
  ] {
    assert_eq!(reply_file_path(&folder, uri), None, "{uri}");
  }
}

#[test]
fn images_stay_inside_the_folder_of_the_document() {
  let dir = tempfile::tempdir().unwrap();
  let docs = dir.path().join("docs");
  std::fs::create_dir_all(docs.join("img")).unwrap();
  std::fs::write(docs.join("img/a.png"), "x").unwrap();
  std::fs::write(dir.path().join("secret.png"), "x").unwrap();
  assert!(local_image(&docs, "img/a.png").is_some());
  assert!(local_image(&docs, "./img/a.png").is_some());
  for uri in ["../secret.png", "/etc/hosts", "https://example.com/a.png", "file:///a.png", "img/missing.png"] {
    assert!(local_image(&docs, uri).is_none(), "{uri}");
  }
  #[cfg(unix)]
  {
    std::os::unix::fs::symlink(dir.path().join("secret.png"), docs.join("link.png")).unwrap();
    assert!(local_image(&docs, "link.png").is_none());
  }
}

#[test]
fn replies_show_only_picture_files_of_this_computer() {
  let dir = tempfile::tempdir().unwrap();
  let folder = dir.path().join("project");
  std::fs::create_dir_all(&folder).unwrap();
  let outside = dir.path().join("a shot.PNG");
  std::fs::write(&outside, "x").unwrap();
  std::fs::write(folder.join("near.jpg"), "x").unwrap();
  std::fs::write(folder.join("notes.txt"), "x").unwrap();
  assert!(reply_image(&folder, "near.jpg").is_some());
  assert!(reply_image(&folder, "../a%20shot.PNG").is_some());
  assert!(reply_image(&folder, outside.to_str().unwrap()).is_some());
  for uri in ["https://example.com/a.png", "file:///a.png", "data:image/png;base64,AA", "//server/a.png", "notes.txt", "missing.png", ""] {
    assert!(reply_image(&folder, uri).is_none(), "{uri}");
  }
}
