//! Checks the bounded readers behind the JSON, table and hexadecimal viewers with well formed, malformed and large input.

use std::fs;
use ws_index::structured::{
  hex_line, is_binary_file, json_tree, read_start, table, Format, LARGEST_DOCUMENT, MAX_COLUMNS, MAX_HEX_BYTES, MAX_NODES, MAX_ROWS,
};

#[test]
fn a_document_becomes_a_tree_in_order_and_bad_input_says_why() {
  let tree = json_tree(r#"{"a":[1,"two"],"b":{},"c":null}"#).unwrap();
  let shown: Vec<_> = tree.nodes.iter().map(|node| (node.depth, node.key.as_str(), node.value.as_str(), node.branch)).collect();
  assert_eq!(
    shown,
    [(0, "", "{3}", true), (1, "a", "[2]", true), (2, "0", "1", false), (2, "1", "\"two\"", false), (1, "b", "{0}", false), (1, "c", "null", false)]
  );
  assert!(json_tree("{").unwrap_err().contains("Not valid JSON"));
  assert!(json_tree(&"[".repeat(100_000)).is_err(), "nesting is limited, not a stack overflow");
  assert!(json_tree(&" ".repeat(LARGEST_DOCUMENT + 1)).unwrap_err().contains("too large"));
  let wide = format!("[{}0]", "0,".repeat(MAX_NODES));
  let tree = json_tree(&wide).unwrap();
  assert!(tree.truncated && tree.nodes.len() == MAX_NODES);
}

#[test]
fn delimited_text_keeps_quoted_fields_and_is_cut_at_the_limits() {
  let read = table("\u{feff}name,note\r\n\"a, b\",\"say \"\"hi\"\"\nagain\"\nlast,", ',').unwrap();
  assert_eq!(read.rows, [vec!["name", "note"], vec!["a, b", "say \"hi\"\nagain"], vec!["last", ""]]);
  assert!(!read.truncated);
  assert_eq!(table("a\tb\n", '\t').unwrap().rows, [vec!["a", "b"]]);
  assert!(table("\"open", ',').is_err());
  assert!(table("", ',').unwrap().rows.is_empty());
  let long = table(&"x\n".repeat(MAX_ROWS + 1), ',').unwrap();
  assert!(long.truncated && long.rows.len() == MAX_ROWS);
  let wide = table(&",".repeat(MAX_COLUMNS), ',').unwrap();
  assert!(wide.truncated && wide.rows[0].len() == MAX_COLUMNS);
}

#[test]
fn a_final_quoted_empty_field_is_kept_with_or_without_a_line_break() {
  // Each pair must give the same records.
  assert_eq!(table("\"\"", ',').unwrap().rows, [vec![""]]);
  assert_eq!(table("\"\"\n", ',').unwrap().rows, [vec![""]]);
  assert_eq!(table("header\n\"\"", ',').unwrap().rows, [vec!["header"], vec![""]]);
  assert_eq!(table("header\n\"\"\n", ',').unwrap().rows, [vec!["header"], vec![""]]);
  // The same holds for tab separated text, a byte order mark and CRLF endings.
  assert_eq!(table("\u{feff}h\r\n\"\"", '\t').unwrap().rows, [vec!["h"], vec![""]]);
  assert_eq!(table("\u{feff}h\r\n\"\"\r\n", '\t').unwrap().rows, [vec!["h"], vec![""]]);
  // A trailing empty quoted field after a delimiter keeps its column, and empty input stays empty.
  assert_eq!(table("a,\"\"", ',').unwrap().rows, [vec!["a", ""]]);
  assert!(table("", ',').unwrap().rows.is_empty());
  assert!(table("\n", ',').unwrap().rows == [vec![""]]);
}

#[test]
fn binary_files_are_told_from_text_and_shown_in_hexadecimal() {
  let dir = tempfile::tempdir().unwrap();
  let binary = dir.path().join("a.bin");
  let text = dir.path().join("a.txt");
  fs::write(&binary, [b'A', 0, 0xff]).unwrap();
  // A character cut where the sniffing stops is still text.
  fs::write(&text, format!("{}é", "a".repeat(8 * 1024 - 1))).unwrap();
  assert!(is_binary_file(&binary));
  assert!(!is_binary_file(&text));
  assert!(!is_binary_file(&dir.path().join("missing")));
  let (bytes, size) = read_start(&binary).unwrap();
  assert_eq!(size, 3);
  let line = hex_line(&bytes, 0);
  assert!(line.starts_with("00000000  41 00 ff ") && line.ends_with("  A.."), "{line}");
  assert!(hex_line(&bytes, 1).starts_with("00000010"));
  fs::write(&binary, vec![0; MAX_HEX_BYTES + 100]).unwrap();
  let (bytes, size) = read_start(&binary).unwrap();
  assert_eq!((bytes.len(), size), (MAX_HEX_BYTES, MAX_HEX_BYTES as u64 + 100));
  assert_eq!(Format::for_path("a.CSV".as_ref()), Some(Format::Table(',')));
  assert_eq!(Format::for_path("a.rs".as_ref()), None);
}
