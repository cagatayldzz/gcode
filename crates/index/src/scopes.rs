//! The lines that open the blocks around a place in a text, found from indentation alone so that it works for any language:
//! what sticky scroll keeps in sight while the body of a long function scrolls by.

/// The most headers returned; the outermost are kept.
pub const MAX_SCOPES: usize = 4;

/// The indices of the lines that open the blocks the line `first_visible` is inside, outermost first.
pub fn enclosing_lines(lines: &[&str], first_visible: usize) -> Vec<usize> {
  // A blank first line belongs to the block of the text that follows it.
  let Some(mut inside) = lines.get(first_visible..).into_iter().flatten().find(|line| !line.trim().is_empty()).map(|line| indent(line)) else {
    return Vec::new();
  };
  let mut found = Vec::new();
  for (index, line) in lines.iter().enumerate().take(first_visible.min(lines.len())).rev() {
    if inside == 0 {
      break;
    }
    if opens_no_block(line.trim()) || indent(line) >= inside {
      continue;
    }
    inside = indent(line);
    found.push(index);
  }
  found.reverse();
  found.truncate(MAX_SCOPES);
  found
}

/// The width of a line's leading white space; a tab counts as four columns, so mixed files still nest in order.
fn indent(line: &str) -> usize {
  line.chars().take_while(|character| matches!(character, ' ' | '\t')).map(|character| if character == '\t' { 4 } else { 1 }).sum()
}

/// Whether a line cannot be the header of a block: blank, a lone bracket (the header is the line above it) or a comment.
fn opens_no_block(line: &str) -> bool {
  line.is_empty()
    || line.chars().all(|character| "{}()[];,".contains(character))
    || ["//", "/*", "*", "--", "<!--"].iter().any(|start| line.starts_with(start))
}
