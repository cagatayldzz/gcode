//! A phone agrees to a request only as it is now, and never to one too long to read there.

use serde_json::{json, Value};
use ws_remote::{Decision, Refusal, Review, PREVIEW_LIMIT, REVIEW_LIMIT};

/// The characters the pretty form of `{"command": ""}` takes besides the command itself.
const FRAME: usize = "{\n  \"command\": \"\"\n}".len();

/// A review of a command whose whole input is `length` characters, made of `letter`.
fn command(length: usize, letter: &str) -> Review {
  review("1", &json!({ "command": letter.repeat(length - FRAME) }))
}

/// A review of a permission request.
fn review(id: &str, input: &Value) -> Review {
  Review::new(id, "Bash", input, &Value::Null, false)
}

/// At the limit everything is in the preview; one character more and it is marked as cut.
#[test]
fn marks_an_input_above_the_preview_limit_as_incomplete() {
  for letter in ["a", "ğ", "🙂"] {
    let whole = command(PREVIEW_LIMIT, letter);
    assert!(whole.complete());
    assert_eq!(whole.preview(), whole.input().unwrap());
    let cut = command(PREVIEW_LIMIT + 1, letter);
    assert!(!cut.complete());
    assert_eq!(cut.preview().chars().count(), PREVIEW_LIMIT + 1);
    assert!(cut.preview().ends_with('…'));
    assert_eq!(cut.input().unwrap().chars().count(), PREVIEW_LIMIT + 1);
  }
}

/// Neither no revision nor another one agrees to anything, while refusing needs none.
#[test]
fn accepts_an_approval_only_for_the_current_revision() {
  let review = command(PREVIEW_LIMIT + 1, "ğ");
  for decision in [Decision::Allow, Decision::Always] {
    assert_eq!(review.permits(decision, None), Err(Refusal::Stale));
    assert_eq!(review.permits(decision, Some("other")), Err(Refusal::Stale));
    assert_eq!(review.permits(decision, Some(review.revision())), Ok(()));
  }
  assert_eq!(review.permits(Decision::Deny, None), Ok(()));
}

/// A request replaced under the same id, even past the cut, is not agreed to by what was read of the earlier one.
#[test]
fn refuses_the_revision_of_a_replaced_request() {
  let start = "é".repeat(PREVIEW_LIMIT);
  let read = review("1", &json!({ "command": format!("{start} ls") }));
  let replaced = review("1", &json!({ "command": format!("{start} rm -rf .") }));
  assert_eq!(read.preview(), replaced.preview());
  assert_eq!(replaced.permits(Decision::Allow, Some(read.revision())), Err(Refusal::Stale));
  let remembered = Review::new("1", "Bash", &json!({ "command": format!("{start} ls") }), &json!(["Bash(*)"]), false);
  assert_eq!(remembered.permits(Decision::Always, Some(read.revision())), Err(Refusal::Stale));
}

/// Past what a phone can be asked to read, only refusing is left.
#[test]
fn leaves_a_very_long_input_to_the_computer() {
  let readable = command(REVIEW_LIMIT, "🙂");
  assert!(!readable.desktop_only());
  assert_eq!(readable.permits(Decision::Allow, Some(readable.revision())), Ok(()));
  let long = command(REVIEW_LIMIT + 1, "🙂");
  assert!(long.desktop_only());
  assert_eq!(long.input(), Err(Refusal::TooLarge));
  assert_eq!(long.permits(Decision::Allow, Some(long.revision())), Err(Refusal::TooLarge));
  assert_eq!(long.permits(Decision::Always, Some(long.revision())), Err(Refusal::TooLarge));
  assert_eq!(long.permits(Decision::Deny, None), Ok(()));
}

/// A plan reaches the phone whole, however long it is.
#[test]
fn takes_what_is_sent_whole_as_complete() {
  let plan = Review::new("1", "ExitPlanMode", &json!({ "plan": "a".repeat(REVIEW_LIMIT + 1) }), &Value::Null, true);
  assert!(plan.complete() && !plan.desktop_only());
  assert_eq!(plan.permits(Decision::Allow, Some(plan.revision())), Ok(()));
}
