//! Generated text for the finder of conflict blocks.

use proptest::prelude::*;

proptest! {
  /// Every block that is found lies inside the text, holds its two sides in order and starts and ends on its markers.
  #[test]
  fn regions_stay_inside_the_text(
    lines in prop::collection::vec(prop_oneof!["<<<<<<< ?[a-z]{0,4}", "=======", ">>>>>>> ?[a-z]{0,4}", "\\PC{0,12}"], 0..60),
  ) {
    let text = lines.join("\n");
    let found: Vec<&str> = text.lines().collect();
    let mut last_end = 0;
    for region in ws_git::conflict_markers::conflict_regions(&text) {
      prop_assert!(region.lines.start >= last_end && region.lines.end <= found.len());
      prop_assert!(region.ours.start <= region.ours.end && region.ours.end < region.theirs.start && region.theirs.start <= region.theirs.end);
      prop_assert!(found[region.lines.start].starts_with("<<<<<<<") && found[region.lines.end - 1].starts_with(">>>>>>>"));
      last_end = region.lines.end;
    }
  }
}
