//! Checks the block headers sticky scroll shows.

use ws_index::scopes::{enclosing_lines, MAX_SCOPES};

#[test]
fn the_headers_around_a_line_are_found_outermost_first_without_closed_blocks() {
  let text = [
    "impl Thing {",
    "  fn done() {",
    "    work();",
    "  }",
    "",
    "  // About run.",
    "  fn run()",
    "  {",
    "    if ready {",
    "",
    "      go();",
    "    }",
    "  }",
    "}",
  ];
  assert_eq!(enclosing_lines(&text, 10), [0, 6, 8]);
  // A blank line belongs to the block of what follows it.
  assert_eq!(enclosing_lines(&text, 9), [0, 6, 8]);
  assert!(enclosing_lines(&text, 0).is_empty());
  assert!(enclosing_lines(&text, 100).is_empty());
  assert!(enclosing_lines(&[], 0).is_empty());
}

#[test]
fn deep_nesting_keeps_the_outermost_headers() {
  let text: Vec<String> = (0..8).map(|depth| format!("{}level {depth}", "\t".repeat(depth))).collect();
  let lines: Vec<&str> = text.iter().map(String::as_str).collect();
  assert_eq!(enclosing_lines(&lines, 7), (0..MAX_SCOPES).collect::<Vec<_>>());
}
