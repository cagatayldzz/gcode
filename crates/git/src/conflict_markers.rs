//! Conflict regions (`<<<<<<<` … `>>>>>>>`) in the text of a file that a merge left in the working tree.

use std::ops::Range;

/// One conflict: the whole marked block, and the lines of the two sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictRegion {
  /// Zero-based lines from the opening marker to the closing marker, both included.
  pub lines: Range<usize>,
  /// The lines kept from the current branch, between the opening marker and the next marker (the ancestor marker of a `diff3` or
  /// `zdiff3` block, otherwise the separator).
  pub ours: Range<usize>,
  /// The lines of the common ancestor between the `|||||||` marker and the separator; `None` for a block without that section. It
  /// belongs to neither side, so choosing a side never keeps it.
  pub ancestor: Option<Range<usize>>,
  /// The lines coming from the other branch, between the separator and the closing marker.
  pub theirs: Range<usize>,
}

/// The markers seen so far of the block being read.
struct OpenBlock {
  /// The line of the opening marker.
  start: usize,
  /// The line of the `|||||||` marker, when the block has an ancestor section.
  ancestor: Option<usize>,
  /// The line of the `=======` separator.
  separator: Option<usize>,
}

/// Finds the complete conflict blocks of `text`. A block that is not closed, that is nested in another, or whose markers are out of
/// order is skipped. The ancestor section of a `diff3` or `zdiff3` block is reported apart from the two sides.
pub fn conflict_regions(text: &str) -> Vec<ConflictRegion> {
  let mut regions = Vec::new();
  let mut open: Option<OpenBlock> = None;
  for (line, content) in text.lines().enumerate() {
    if content.starts_with("<<<<<<<") {
      // A new opening marker abandons whatever was open: blocks do not nest.
      open = Some(OpenBlock { start: line, ancestor: None, separator: None });
    } else if content.starts_with("|||||||") {
      // The ancestor marker is valid once, between the opening marker and the separator; anywhere else the block is malformed, and
      // dropping it keeps its text from being offered as a side.
      match open.as_mut() {
        Some(block) if block.ancestor.is_none() && block.separator.is_none() => block.ancestor = Some(line),
        _ => open = None,
      }
    } else if content.starts_with("=======") && content.trim_end() == "=======" {
      if let Some(block) = open.as_mut() {
        if block.separator.is_none() {
          block.separator = Some(line);
        }
      }
    } else if content.starts_with(">>>>>>>") {
      if let Some(OpenBlock { start, ancestor, separator: Some(separator) }) = open.take() {
        // Ours stops at the ancestor marker when there is one, so base lines are never counted as the current branch.
        let ours_end = ancestor.unwrap_or(separator);
        regions.push(ConflictRegion {
          lines: start..line + 1,
          ours: start + 1..ours_end,
          ancestor: ancestor.map(|marker| marker + 1..separator),
          theirs: separator + 1..line,
        });
      }
      open = None;
    }
  }
  regions
}
