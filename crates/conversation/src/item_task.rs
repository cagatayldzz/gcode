//! The words a conversation starts with for an issue or a pull request. The desktop app and the mobile app start the same ones, so
//! that either one links the conversation to the item.

use crate::{ISSUE_ASK, PULL_REQUEST_ASK};

/// The most of the item's text that goes into the message, in characters.
const BODY_LIMIT: usize = 4_000;

/// The first message about an item. The line `Issue #N: <address>` is what links the conversation to the issue.
pub fn item_task(pull: bool, number: u64, url: &str, title: &str, body: &str) -> String {
  let (ask, noun) = if pull { (PULL_REQUEST_ASK, "Pull request") } else { (ISSUE_ASK, "Issue") };
  let cut: String = body.chars().take(BODY_LIMIT).collect();
  // A cut text says so, so that the assistant reads the rest rather than working from a part of the requirements.
  let rest = if cut.len() < body.len() { "\n\n[The text goes on; read the rest at the address above.]" } else { "" };
  format!("{ask}\n\n{noun} #{number}: {url}\n{title}\n\n{}{rest}", cut.trim()).trim_end().to_string()
}
