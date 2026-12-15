//! Checks which links and images a Markdown preview may follow.

use ws_ui::markdown_safety::{is_safe_link, local_image};

#[test]
fn only_web_and_mail_links_are_opened() {
  assert!(is_safe_link("https://example.com"));
  assert!(is_safe_link(" HTTP://example.com"));
  assert!(is_safe_link("mailto:a@example.com"));
  for url in ["file:///etc/passwd", "javascript:alert(1)", "vscode://x", "../other.md", "#section", "", "é"] {
    assert!(!is_safe_link(url), "{url}");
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
