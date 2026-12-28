//! Large-file mode: which editor features stay on as a file grows. Files up to [`crate::editor_budget`]'s limit open, but a big one
//! costs the language server and the line-by-line extras more than they give, so they switch off at a stated size.

/// From this size the language server is not told about the file: it re-parses on every keystroke.
pub const LANGUAGE_SERVER_OFF_BYTES: u64 = 1024 * 1024;

/// The features a file of some size gets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileFeatures {
  pub language_server: bool,
}

impl FileFeatures {
  /// Whether anything is off, so the status bar can say the file is in large-file mode.
  pub fn limited(self) -> bool {
    !self.language_server
  }
}

/// The features for a file of `bytes` bytes.
pub fn features_for(bytes: u64) -> FileFeatures {
  FileFeatures { language_server: bytes < LANGUAGE_SERVER_OFF_BYTES }
}
