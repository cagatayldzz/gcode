//! The builders of view elements.

use ws_extensions::{ItemAction, Node, TextStyle, Tone};

/// Modifiers change the elements they apply to and leave the others as they were.
#[test]
fn modifiers_apply_only_to_the_elements_they_belong_to() {
  let text = Node::text("Hello").style(TextStyle::Bold).tone(Tone::Muted).pad().live();
  assert_eq!(text, Node::Text { text: "Hello".into(), style: TextStyle::Bold, tone: Tone::Muted });
  let input = Node::input("body").lines(99).live().fill();
  assert!(matches!(input, Node::Input { lines: 20, live: true, fill: true, .. }));
}

/// An icon path that leaves the icons of the app is dropped.
#[test]
fn icons_are_limited_to_the_icons_of_the_app() {
  assert!(matches!(Node::button("a").icon("icons/x.svg"), Node::Button { icon: Some(_), .. }));
  assert!(matches!(Node::button("a").icon("../secret.svg"), Node::Button { icon: None, .. }));
  assert!(matches!(Node::item("a", "A").icon("/etc/passwd"), Node::Item { icon: None, .. }));
}

/// `walk` visits every element below a scroll region, a list and a row.
#[test]
fn walk_visits_every_nested_element() {
  let view = Node::scroll("s", [Node::list([Node::item("a", "A").menu([ItemAction::new("x", "X")]), Node::item("b", "B")])]);
  let mut titles = Vec::new();
  view.walk(&mut |node| {
    if let Node::Item { title, .. } = node {
      titles.push(title.clone());
    }
  });
  assert_eq!(titles, ["A", "B"]);
}

/// Only known image formats are stored, under a name made from their content, so the same picture is kept once.
#[test]
fn attachments_are_stored_by_content() {
  let dir = tempfile::tempdir().unwrap();
  let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
  let first = ws_extensions::write_attachment(dir.path(), &png).unwrap();
  assert_eq!(first, ws_extensions::write_attachment(dir.path(), &png).unwrap());
  assert!(first.ends_with(".png") && ws_extensions::is_attachment_name(&first));
  assert!(ws_extensions::write_attachment(dir.path(), b"not an image").is_err());
  assert!(!ws_extensions::is_attachment_name("../secret.png"));
}
