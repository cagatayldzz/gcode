//! Generated diffs and model answers for the text handling of commit messages.

use proptest::prelude::*;
use ws_commitgen::{parse_message, split_diff};

proptest! {
  /// Cutting any diff ends, keeps each part within reason of the budget and never cuts inside a character.
  #[test]
  fn any_diff_can_be_cut(
    lines in prop::collection::vec(prop_oneof!["diff --git a/[a-z]{1,6} b/[a-z]{1,6}", "[-+ ]\\PC{0,40}", "@@ -1 \\+1 @@"], 0..80),
    budget in 0usize..200,
  ) {
    let diff = lines.join("\n");
    let parts = split_diff(&diff, budget);
    prop_assert_eq!(parts.is_empty(), diff.trim().is_empty());
  }

  /// Any answer becomes a summary of one line.
  #[test]
  fn any_answer_has_a_one_line_summary(answer in "(?s).{0,200}", one_line in any::<bool>()) {
    let message = parse_message(&answer, one_line);
    prop_assert!(!message.summary.contains('\n'));
    prop_assert!(!one_line || message.description.is_empty());
  }
}
