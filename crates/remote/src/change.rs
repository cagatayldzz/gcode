//! What turns the conversation a phone has into the current one: the text added to the reply being written, the entries that are
//! new or different, and every other field that differs, as a whole.

use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The entries of a conversation's detail, each with its `position`.
const ITEMS: &str = "items";

/// The reply as far as it has arrived.
const WRITING: &str = "writing";

/// The rows of a followed terminal.
const ROWS: &str = "rows";

/// How many entries before the listed ones are left out.
const EARLIER: &str = "earlier";

/// The fields that differ between two details of one conversation; `None` when there are none.
pub(crate) fn between(old: &Value, new: &Value) -> Option<Map<String, Value>> {
  let (old, new) = (old.as_object()?, new.as_object()?);
  let mut change = Map::new();
  for (name, value) in new {
    let before = old.get(name).unwrap_or(&Value::Null);
    if before == value {
      continue;
    }
    match name.as_str() {
      WRITING => {
        // A reply grows at its end, so only the end is sent. Anything else replaces it.
        let text = value.as_str().unwrap_or_default();
        let grown = before.as_str().and_then(|before| text.strip_prefix(before));
        let edit = grown.map_or_else(|| json!({ "set": text }), |added| json!({ "append": added }));
        change.insert(name.clone(), edit);
      }
      // A terminal mostly drops rows at the top and writes at the bottom.
      ROWS => {
        change.insert(name.clone(), rows(before, value));
      }
      ITEMS => {
        let before: HashMap<u64, &Value> = entries(before).collect();
        let changed: Vec<Value> =
          entries(value).filter(|(position, entry)| before.get(position) != Some(entry)).map(|(_, entry)| entry.clone()).collect();
        change.insert(name.clone(), changed.into());
        // Entries can also go, from either end: the phone keeps those from `earlier` up to `total`.
        let earlier = new.get(EARLIER).and_then(Value::as_u64).unwrap_or_default();
        change.insert(EARLIER.into(), earlier.into());
        change.insert("total".into(), (earlier + entries(value).count() as u64).into());
      }
      // Sent with the entries above, or on its own here when no entry differs.
      _ => {
        change.insert(name.clone(), value.clone());
      }
    }
  }
  (!change.is_empty()).then_some(change)
}

/// The new rows as: drop `drop` rows from the start of the old ones, keep the next `keep`, then add `add`.
fn rows(old: &Value, new: &Value) -> Value {
  let empty = Vec::new();
  let (old, new) = (old.as_array().unwrap_or(&empty), new.as_array().unwrap_or(&empty));
  let matching = |drop: usize| old[drop..].iter().zip(new).take_while(|(old, new)| old == new).count();
  // The shift that keeps the most; the smallest of equal ones.
  let mut best = (0, 0);
  for drop in 0..old.len() {
    if old.len() - drop <= best.1 {
      break;
    }
    let keep = matching(drop);
    if keep > best.1 {
      best = (drop, keep);
    }
  }
  json!({ "drop": best.0, "keep": best.1, "add": new[best.1..] })
}

/// The entries of a list with their positions.
fn entries(list: &Value) -> impl Iterator<Item = (u64, &Value)> {
  list.as_array().into_iter().flatten().filter_map(|entry| Some((entry.get("position")?.as_u64()?, entry)))
}
