//! How much inactive editor state is kept: a number of files and a total of their text, whichever is reached first.

/// How many files keep their editor ready (the open one, files opened before, files prepared by hovering).
pub const MAX_READY_FILES: usize = 24;

/// The total text of the files that keep their editor ready. Each byte of text costs several in the editor (highlighting, minimap,
/// outline), so a few large files could otherwise hold hundreds of megabytes while the count stays low.
pub const MAX_READY_BYTES: usize = 64 * 1024 * 1024;

/// Whether the editors kept ready are more than the budget allows, so the least recently used inactive one must go.
pub fn over_budget(files: usize, bytes: usize) -> bool {
  files > MAX_READY_FILES || bytes > MAX_READY_BYTES
}

/// Whether a file's editor may be dropped to get back under the budget. The file being opened, the tabs of the project on screen and
/// unsaved text stay; a clean tab of another project is read again when that project comes back.
pub fn may_evict(installing: bool, shown_tab: bool, unsaved: bool) -> bool {
  !installing && !shown_tab && !unsaved
}
