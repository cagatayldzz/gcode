//! The output of a Git command is kept in a bounded amount of memory, without losing how it started and ended.

use ws_git::{OutputTail, HEAD_LIMIT, LINE_LIMIT, OMITTED, TAIL_LIMIT};

/// Feeds `chunks` in and returns the kept text with the reported lines.
fn collect<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> (String, Vec<String>) {
  let (mut kept, mut lines) = (OutputTail::default(), Vec::new());
  for chunk in chunks {
    kept.push(chunk, &mut |line| lines.push(line.to_string()));
  }
  let text = kept.finish(&mut |line| lines.push(line.to_string()));
  (text, lines)
}

#[test]
fn short_output_is_kept_as_it_was_written() {
  let (text, lines) = collect([&b"Counting objects: 10%\rCounting objects: 100%\n"[..], b"error: no"]);
  assert_eq!(text, "Counting objects: 10%\rCounting objects: 100%\nerror: no\n");
  assert_eq!(lines, ["Counting objects: 10%", "Counting objects: 100%", "error: no"]);
}

#[test]
fn a_hundred_megabytes_keep_the_first_and_the_last_lines_only() {
  let (mut kept, mut count) = (OutputTail::default(), 0);
  kept.push(b"error: the first line\n", &mut |_| {});
  let block = format!("{}\n", "x".repeat(1023)).repeat(1024);
  for _ in 0..100 {
    kept.push(block.as_bytes(), &mut |_| count += 1);
  }
  kept.push(b"fatal: the last line\n", &mut |_| {});
  let text = kept.finish(&mut |_| {});
  assert!(text.len() <= HEAD_LIMIT + TAIL_LIMIT + OMITTED.len() + 1, "{}", text.len());
  assert!(text.starts_with("error: the first line\n"));
  assert!(text.ends_with("fatal: the last line\n"));
  assert_eq!(text.matches(OMITTED).count(), 1);
  assert_eq!(count, 1, "the same line over and over is reported once");
}

#[test]
fn a_line_without_an_end_is_cut_between_characters() {
  let long = "é".repeat(LINE_LIMIT);
  // One byte in front puts the limit in the middle of a character.
  let (text, lines) = collect([&b"a"[..], long.as_bytes()]);
  assert_eq!(lines.len(), 1);
  assert!(lines[0].ends_with('…') && !lines[0].contains('\u{fffd}'), "cut cleanly");
  assert!(text.len() <= LINE_LIMIT + 4);
}
