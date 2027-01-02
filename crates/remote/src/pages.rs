//! What a phone is sent beyond the first look: older lines of the list of conversations, older entries of a transcript and the
//! whole output of a tool step. Every page is asked for by a cursor that new entries do not move.

use crate::{review::fingerprint, wire};
use serde_json::{json, Value};
use std::cmp::Reverse;
use ws_conversation::{Conversation, Item};

/// The most conversations of the overview, newest first; one that waits for the user is listed however old it is.
pub const OVERVIEW_THREADS: usize = 200;

/// The most conversations of one older page.
pub const THREAD_PAGE: usize = 100;

/// The most entries of one older page of a transcript.
pub const ENTRY_PAGE: usize = 150;

/// The most characters of a tool step's output in one piece.
pub const OUTPUT_PIECE: usize = 20_000;

/// Where a line stands in the list: the newest first, and by id among those of the same time.
fn key(line: &Value) -> (Reverse<u64>, &str) {
  (Reverse(line["updated"].as_u64().unwrap_or_default()), line["id"].as_str().unwrap_or_default())
}

/// The cursor that leads to what comes after a line.
fn cursor(line: &Value) -> String {
  let (Reverse(updated), id) = key(line);
  format!("{updated}:{id}")
}

/// The lines of the overview and, when some are left out, the cursor to ask for them with.
pub fn first_page(mut lines: Vec<Value>) -> (Vec<Value>, Option<String>) {
  lines.sort_by(|a, b| key(a).cmp(&key(b)));
  if lines.len() <= OVERVIEW_THREADS {
    return (lines, None);
  }
  let older = cursor(&lines[OVERVIEW_THREADS - 1]);
  // A request must stay findable however far down its conversation is.
  let beyond: Vec<Value> = lines.split_off(OVERVIEW_THREADS).into_iter().filter(|line| line["waiting"].as_u64().unwrap_or_default() > 0).collect();
  lines.extend(beyond);
  (lines, Some(older))
}

/// The page of lines after the cursor `before`; nothing for a cursor that is not one.
pub fn older_threads(mut lines: Vec<Value>, before: &str) -> Option<Value> {
  let (updated, id) = before.split_once(':')?;
  let after = (Reverse(updated.parse().ok()?), id);
  lines.retain(|line| key(line) > after);
  lines.sort_by(|a, b| key(a).cmp(&key(b)));
  let more = lines.len() > THREAD_PAGE;
  lines.truncate(THREAD_PAGE);
  let older = lines.last().filter(|_| more).map(cursor);
  Some(json!({ "threads": lines, "older": older }))
}

/// A short name of an entry that stays while the entry is the same: its kind with its words, its call or its duration. What
/// arrives later, such as a tool's output, does not count. The phone computes the same from what it was sent.
pub fn mark(item: &Item) -> String {
  let content = match item {
    Item::User { text, .. } => format!("user\n{text}"),
    Item::Reply { text, .. } => format!("reply\n{text}"),
    Item::Thought { text } => format!("thought\n{text}"),
    Item::Tool { id, .. } => format!("tool\n{id}"),
    Item::Worked { milliseconds } => format!("worked\n{milliseconds}"),
    Item::Notice { text, .. } => format!("notice\n{text}"),
  };
  fingerprint(&content)
}

/// Whether the entry at `position` is still the one the phone holds there.
fn holds(conversation: &Conversation, position: usize, known: &str) -> bool {
  conversation.items.get(position).is_some_and(|item| mark(item) == known)
}

/// Up to `limit` entries that end before `before`. `at` and `known` name an entry the phone holds; when it is no longer there,
/// the transcript was rewritten and the phone is told to start over.
pub fn entries(conversation: &Conversation, at: usize, known: &str, before: usize, limit: usize) -> Value {
  if !holds(conversation, at, known) {
    return json!({ "reset": true });
  }
  let total = conversation.items.len();
  let end = before.min(total);
  let start = end.saturating_sub(limit.min(ENTRY_PAGE));
  let items: Vec<Value> = (start..end).map(|position| wire::item_value(position, &conversation.items[position], &conversation.about)).collect();
  json!({ "items": items, "earlier": start, "total": total })
}

/// The piece of a tool step's summary and output that starts at the character `offset`, with where the next one starts. Nothing
/// when the step at `position` is not the one the phone holds.
pub fn tool_output(conversation: &Conversation, position: usize, known: &str, offset: usize) -> Option<Value> {
  if !holds(conversation, position, known) {
    return None;
  }
  let Item::Tool { summary, output, .. } = &conversation.items[position] else { return None };
  let whole = match output {
    Some(output) => format!("{summary}\n\n{output}"),
    None => summary.clone(),
  };
  let mut rest = whole.chars().skip(offset);
  let text: String = rest.by_ref().take(OUTPUT_PIECE).collect();
  let next = rest.next().map(|_| offset + OUTPUT_PIECE);
  Some(json!({ "text": text, "next": next }))
}
