//! The older pages a phone asks for: every conversation and entry is reached once while new ones arrive, and a transcript that was
//! rewritten is not mixed with what the phone holds.

use serde_json::{json, Value};
use std::collections::HashSet;
use ws_conversation::{Conversation, Item};

/// A line of the list as far as paging looks at it.
fn line(number: u64, updated: u64, waiting: u64) -> Value {
  json!({ "id": format!("t{number:04}"), "updated": updated, "waiting": waiting })
}

/// The ids of a list of lines.
fn ids(lines: &[Value]) -> Vec<String> {
  lines.iter().map(|line| line["id"].as_str().unwrap().to_string()).collect()
}

/// A conversation of `count` messages.
fn conversation(count: usize) -> Conversation {
  let mut conversation = Conversation::default();
  for number in 0..count {
    conversation.items.push(Item::User { text: format!("message {number}"), at: 1 });
  }
  conversation
}

/// With one conversation more than the overview holds, the oldest is on the next page, once, also when new ones arrived.
#[test]
fn the_oldest_conversation_is_reached_once() {
  let mut lines: Vec<Value> = (0..201).map(|number| line(number, 1_000 + number, 0)).collect();
  let (first, older) = ws_remote::first_page(lines.clone());
  assert_eq!(first.len(), ws_remote::OVERVIEW_THREADS);
  let older = older.expect("one is left out");

  // New ones arrive and push others down; the cursor still leads to what it led to.
  lines.extend((201..205).map(|number| line(number, 2_000 + number, 0)));
  let page = ws_remote::older_threads(lines, &older).unwrap();
  let rest = page["threads"].as_array().unwrap();
  assert_eq!(ids(rest), ["t0000"]);
  assert_eq!(page["older"], Value::Null);
  let seen: HashSet<String> = ids(&first).into_iter().chain(ids(rest)).collect();
  assert_eq!(seen.len(), 201);
}

/// Pages follow each other without a gap or a repeat, among conversations of the same time too.
#[test]
fn pages_of_conversations_of_one_time_do_not_overlap() {
  let lines: Vec<Value> = (0..450).map(|number| line(number, 5, 0)).collect();
  let (first, mut older) = ws_remote::first_page(lines.clone());
  let mut seen = ids(&first);
  while let Some(cursor) = older {
    let page = ws_remote::older_threads(lines.clone(), &cursor).unwrap();
    seen.extend(ids(page["threads"].as_array().unwrap()));
    older = page["older"].as_str().map(str::to_string);
  }
  assert_eq!(seen, ids(&lines));
}

/// A conversation that waits for the user is in the overview however old it is, and the cursor is not moved by it.
#[test]
fn a_waiting_conversation_is_listed_beyond_the_first_page() {
  let mut lines: Vec<Value> = (1..=250).map(|number| line(number, 1_000 + number, 0)).collect();
  lines.push(line(0, 1, 1));
  let (first, older) = ws_remote::first_page(lines);
  assert_eq!(first.len(), ws_remote::OVERVIEW_THREADS + 1);
  assert_eq!(first.last().unwrap()["id"], "t0000");
  assert_eq!(older.unwrap(), "1051:t0051");
}

/// What is not a cursor is refused.
#[test]
fn a_cursor_that_is_none_is_refused() {
  for cursor in ["", "abc", "x:y"] {
    assert!(ws_remote::older_threads(Vec::new(), cursor).is_none(), "{cursor}");
  }
}

/// With one entry more than a look carries, the first is reached by one page, also while more are written.
#[test]
fn the_first_entry_is_reached_once() {
  let mut conversation = conversation(151);
  let detail = ws_remote::detail(&conversation, "", &[], "");
  assert_eq!((&detail["earlier"], detail["items"].as_array().unwrap().len()), (&json!(1), 150));
  let held = ws_remote::mark(&conversation.items[1]);
  conversation.items.push(Item::User { text: "new".into(), at: 2 });

  let page = ws_remote::entries(&conversation, 1, &held, 1, 150);
  assert_eq!((&page["earlier"], &page["total"]), (&json!(0), &json!(152)));
  let items = page["items"].as_array().unwrap();
  assert_eq!((items.len(), &items[0]["position"], &items[0]["text"]), (1, &json!(0), &json!("message 0")));
}

/// A transcript that was rewritten where the phone holds it answers with a reset.
#[test]
fn a_rewritten_transcript_is_not_paged() {
  let mut conversation = conversation(10);
  let held = ws_remote::mark(&conversation.items[5]);
  conversation.items.truncate(5);
  assert_eq!(ws_remote::entries(&conversation, 5, &held, 5, 150), json!({ "reset": true }));
  conversation.items.push(Item::User { text: "other".into(), at: 3 });
  assert_eq!(ws_remote::entries(&conversation, 5, &held, 5, 150), json!({ "reset": true }));
}

/// The marks the phone computes too; `PagingTests.swift` holds the same.
#[test]
fn marks_are_those_the_phone_computes() {
  let tool = Item::Tool { id: "tool-1".into(), name: "Bash".into(), summary: "ls".into(), output: None, failed: false };
  let marks = [
    ws_remote::mark(&Item::User { text: "Look around".into(), at: 9 }),
    ws_remote::mark(&tool),
    ws_remote::mark(&Item::Worked { milliseconds: 1_200 }),
  ];
  assert_eq!(marks, ["236236dcb065ac59e5a9a172", "37cb60977597ce6f5995b8f2", "b6dd9a8af8440e065ef0140d"]);
}

/// A long output is cut in a look, told as cut, and read whole piece by piece.
#[test]
fn a_long_output_is_read_in_pieces() {
  let output = "é".repeat(ws_remote::OUTPUT_PIECE + 10);
  let mut conversation = Conversation::default();
  conversation.items.push(Item::Tool { id: "t".into(), name: "Bash".into(), summary: "ls".into(), output: Some(output.clone()), failed: false });
  let detail = ws_remote::detail(&conversation, "", &[], "");
  assert_eq!(detail["items"][0]["cut"], true);
  let held = ws_remote::mark(&conversation.items[0]);

  let first = ws_remote::tool_output(&conversation, 0, &held, 0).unwrap();
  let next = first["next"].as_u64().unwrap() as usize;
  let last = ws_remote::tool_output(&conversation, 0, &held, next).unwrap();
  assert_eq!(last["next"], Value::Null);
  let whole = format!("{}{}", first["text"].as_str().unwrap(), last["text"].as_str().unwrap());
  assert_eq!(whole, format!("ls\n\n{output}"));
  assert!(ws_remote::tool_output(&conversation, 0, "other", 0).is_none());
}
