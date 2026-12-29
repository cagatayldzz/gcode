//! Closing an issue whose work was pushed, with one comment that names the commit. It can be repeated after any failure: what
//! is done already is not done again.

use crate::{Reason, Tracker};

/// Comments under issue `number` with `comment` (the text and the commit it names) and closes it. A comment that names the commit
/// already is not written again. An issue someone else closed is only commented with `comment_closed`.
pub fn deliver(tracker: &Tracker, number: u64, comment: Option<(&str, &str)>, comment_closed: bool) -> Result<(), String> {
  let issue = tracker.get_issue(number)?;
  if let Some((body, commit)) = comment.filter(|_| issue.open || comment_closed) {
    if !tracker.comments(number)?.iter().any(|written| written.body.contains(commit)) {
      tracker.comment(number, body)?;
    }
  }
  if issue.open {
    tracker.close(number, Some(Reason::Completed))?;
  }
  Ok(())
}
