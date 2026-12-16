//! Large-file mode: which editor features stay on as a file grows. Files up to [`crate::editor_budget`]'s limit open, but a big one
//! costs the language server, the minimap and the line-by-line extras more than they give, so each switches off at a stated size.

/// From this size the minimap is not built: it samples the whole text.
pub const MINIMAP_OFF_BYTES: u64 = 1024 * 1024;

/// From this size the language server is not told about the file: it re-parses on every keystroke.
pub const LANGUAGE_SERVER_OFF_BYTES: u64 = 1024 * 1024;

/// From this size the headers of the enclosing blocks are not kept in sight: they are found by reading the text above.
pub const STICKY_SCROLL_OFF_BYTES: u64 = 1024 * 1024;

/// The features a file of some size gets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileFeatures {
  pub minimap: bool,
  pub language_server: bool,
  pub sticky_scroll: bool,
}

impl FileFeatures {
  /// Whether anything is off, so the status bar can say the file is in large-file mode.
  pub fn limited(self) -> bool {
    !self.minimap || !self.language_server || !self.sticky_scroll
  }
}

/// The features for a file of `bytes` bytes.
pub fn features_for(bytes: u64) -> FileFeatures {
  FileFeatures {
    minimap: bytes < MINIMAP_OFF_BYTES,
    language_server: bytes < LANGUAGE_SERVER_OFF_BYTES,
    sticky_scroll: bytes < STICKY_SCROLL_OFF_BYTES,
  }
}
