//! The marks that name a project in a message.

use std::path::Path;
use ws_ui::project_marks::{find, mark, readable};

/// A mark is read back with its name and folder, also beside other brackets and with spaces in the folder.
#[test]
fn a_mark_is_read_back() {
  let named = mark("web hub", Path::new("/tmp/my projects/hub (old)"));
  let text = format!("[Image #1] look at {named} and [this](https://example.com)");
  let found: Vec<_> = find(&text).collect();
  assert_eq!(found.len(), 1);
  assert_eq!(found[0].name, "web hub");
  assert_eq!(found[0].path, Path::new("/tmp/my projects/hub (old)"));
  assert_eq!(&text[found[0].range.clone()], named);
  assert_eq!(readable(&text), "[Image #1] look at [web hub] and [this](https://example.com)");
}

/// A mark that was cut or edited by hand stays plain text.
#[test]
fn a_broken_mark_is_left_alone() {
  for text in ["[hub](<project:/tmp/hub", "hub](<project:/tmp/hub>)", "[hub](<project:>)"] {
    assert_eq!(find(text).count(), 0, "{text}");
    assert_eq!(readable(text), text);
  }
}
