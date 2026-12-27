/// A used up limit is told apart from other errors of a turn, as the programs word it.
#[test]
fn a_used_up_limit_is_recognized_in_a_turn_error() {
  assert!(ws_conversation::limit_reached("Claude AI usage limit reached|1700000000"));
  assert!(ws_conversation::limit_reached("You've hit your limit · resets 3pm"));
  assert!(!ws_conversation::limit_reached("Prompt is too long"));
}
