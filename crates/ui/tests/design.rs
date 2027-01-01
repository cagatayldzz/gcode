//! Designs: which addresses are theirs, what is served and written, and how a new one starts.

use std::fs;
use ws_ui::design::{asked, create, designs, respond, root_of, url_of};

/// The list and each design lead back to their project, also when the path has spaces; other addresses do not.
#[test]
fn design_addresses_name_their_project() {
  let project = tempfile::tempdir().expect("a folder");
  let root = project.path().join("my project");
  assert_eq!(root_of(&url_of(&root)), Some(root.clone()));
  assert_eq!(root_of("design://local/p/designs/a.design.html"), Some("/p".into()));
  assert_eq!(root_of("http://localhost:3000/design.html"), None);
  assert_eq!(root_of("design://local/etc/passwd"), None);
}

/// A new design is listed and served, and a second one with its name does not replace it.
#[test]
fn new_design_is_listed_and_kept() {
  let project = tempfile::tempdir().expect("a folder");
  let file = create(project.path(), "Store visuals").expect("a design");
  assert_eq!(designs(project.path()), std::slice::from_ref(&file));
  assert!(create(project.path(), "Store visuals").is_err());
  assert_eq!(respond(project.path(), &file.display().to_string(), "", b"").status, 200);
}

/// Saving replaces only the data, and is refused when the file changed since the page read it.
#[test]
fn saving_keeps_work_written_in_between() {
  let project = tempfile::tempdir().expect("a folder");
  let file = create(project.path(), "One").expect("a design");
  let path = file.display().to_string();
  let version = String::from_utf8(respond(project.path(), &path, "version", b"").body).expect("a number");
  let data = br#"<script type="application/json" id="canvas">{"saved":true}</script>"#;
  assert_eq!(respond(project.path(), &path, "save&version=0", data).status, 409);
  assert_eq!(respond(project.path(), &path, &format!("save&version={version}"), data).status, 200);
  let text = fs::read_to_string(&file).expect("the design");
  assert!(text.contains(r#"{"saved":true}"#) && text.contains(r#"<script id="runtime">"#));
}

/// Nothing outside the designs of the project is served.
#[test]
fn only_designs_are_served() {
  let project = tempfile::tempdir().expect("a folder");
  let secret = project.path().join("secret.txt");
  fs::write(&secret, "secret").expect("a file");
  assert_eq!(respond(project.path(), &secret.display().to_string(), "", b"").status, 404);
  assert_eq!(asked("ask", b"  "), None);
}
