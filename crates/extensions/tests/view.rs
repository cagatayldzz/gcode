use serde_json::json;
use ws_extensions::{Node, View};

/// A heading node carries its text and a count given as a number or as text; without a count it has none.
#[test]
fn a_heading_reads_its_count_as_a_number_or_as_text() {
  let view = View::parse(&json!({"sidebar": {"kind": "column", "children": [
    {"kind": "heading", "text": "iOS devices", "count": 2},
    {"kind": "heading", "text": "Android devices", "count": "1"},
    {"kind": "heading", "text": "Other"}
  ]}}))
  .unwrap();
  let Node::Column { children, .. } = view.sidebar else { panic!("the sidebar is a column") };
  let headings: Vec<(String, String)> = children
    .into_iter()
    .map(|node| match node {
      Node::Heading { text, count } => (text, count),
      other => panic!("expected a heading, got {other:?}"),
    })
    .collect();
  assert_eq!(headings, vec![("iOS devices".into(), "2".into()), ("Android devices".into(), "1".into()), ("Other".into(), String::new())]);
}
