//! The breakpoints the user set, by file and line.

use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

/// The lines, counted from 0, that execution should stop at in each file. A file without a breakpoint is not listed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoints {
  files: BTreeMap<PathBuf, BTreeSet<u32>>,
}

impl Breakpoints {
  /// Sets the breakpoint of a line, or removes the one that is there. Returns whether the line has one now.
  pub fn toggle(&mut self, path: &Path, line: u32) -> bool {
    let lines = self.files.entry(path.to_path_buf()).or_default();
    let added = !lines.remove(&line) && lines.insert(line);
    if lines.is_empty() {
      self.files.remove(path);
    }
    added
  }

  /// The breakpoint lines of one file.
  pub fn lines(&self, path: &Path) -> impl Iterator<Item = u32> + '_ {
    self.files.get(path).into_iter().flatten().copied()
  }

  /// Every file with its lines.
  pub fn files(&self) -> impl Iterator<Item = (&Path, &BTreeSet<u32>)> {
    self.files.iter().map(|(path, lines)| (path.as_path(), lines))
  }

  /// Moves a file's breakpoints along with an edit that changed its number of lines from `before` to `after` and left the cursor
  /// on `cursor`. Inserted lines end at the cursor; removed lines follow it, and their breakpoints fall onto the cursor's line.
  pub fn follow_edit(&mut self, path: &Path, cursor: u32, before: u32, after: u32) {
    let Some(lines) = self.files.get_mut(path) else { return };
    let moved = if after > before {
      let added = after - before;
      let first = cursor.saturating_sub(added);
      lines.iter().map(|&line| if line > first { line + added } else { line }).collect()
    } else if before > after {
      let removed = before - after;
      lines.iter().map(|&line| if line > cursor { line.saturating_sub(removed).max(cursor) } else { line }).collect()
    } else {
      return;
    };
    *lines = moved;
  }
}
