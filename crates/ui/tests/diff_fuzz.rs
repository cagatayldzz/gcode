//! Generated patches for the diff parser the interface relies on: it reads a repository's patches, which hold any text.

use gpui_kit::component::diff::DiffFile;
use proptest::prelude::*;

proptest! {
  /// Whatever the lines are, parsing returns or fails; it does not panic.
  #[test]
  fn any_patch_is_parsed_or_refused(
    lines in prop::collection::vec(
      prop_oneof![
        "diff --git a/[a-z]{1,4} b/[a-z]{1,4}",
        "(---|\\+\\+\\+) [ab/]{0,3}[a-z]{0,4}",
        "@@ -[0-9]{1,12},?[0-9]{0,12} \\+[0-9]{1,12},?[0-9]{0,12} @@",
        "[-+ \\\\]\\PC{0,30}",
        "(rename from|rename to|new file mode|deleted file mode|Binary files) ?\\PC{0,10}",
      ],
      0..50,
    ),
  ) {
    let _ = DiffFile::parse(&lines.join("\n"));
  }
}
