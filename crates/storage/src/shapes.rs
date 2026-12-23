//! What the nested values of the persisted documents are made of, so that a save can tell a field this build does not know from one
//! it removed itself.

use serde_json::{Map, Value};

/// The layout of one value inside a document, as far as carrying unknown fields over needs it.
#[derive(Debug)]
pub enum Shape {
  /// A value that is replaced as a whole: a text, a number, or a list or map with no fields of its own.
  Value,
  /// An object with a fixed set of fields. A field that is not listed here is one a newer build wrote.
  Fields(&'static [(&'static str, Shape)]),
  /// An object whose fields are all known to the predicate, for sets too large to list.
  Known(fn(&str) -> bool),
  /// An object whose keys are data (a project folder, a profile name): a key that is gone was removed on purpose.
  Entries(&'static Shape),
  /// A list of objects, matched between two saves by these fields. Without fields they are matched by their known content.
  Items(&'static [&'static str], &'static Shape),
  /// The layout declared elsewhere, for one that contains itself.
  Same(&'static Shape),
}

/// Copies into `new` the fields of `old` that `shape` does not know, at every depth.
pub fn carry_unknown(new: &mut Value, old: &Value, shape: &Shape) {
  match shape {
    Shape::Value => {}
    Shape::Same(inner) => carry_unknown(new, old, inner),
    Shape::Fields(fields) => {
      let (Value::Object(new), Value::Object(old)) = (new, old) else { return };
      for (key, kept) in old {
        match fields.iter().find(|(name, _)| name == key) {
          // A known field is this build's to write; only what is inside it may hold something unknown.
          Some((_, inner)) => {
            if let Some(value) = new.get_mut(key) {
              carry_unknown(value, kept, inner);
            }
          }
          None => {
            new.entry(key.clone()).or_insert_with(|| kept.clone());
          }
        }
      }
    }
    Shape::Known(known) => {
      let (Value::Object(new), Value::Object(old)) = (new, old) else { return };
      for (key, kept) in old.iter().filter(|(key, _)| !known(key)) {
        new.entry(key.clone()).or_insert_with(|| kept.clone());
      }
    }
    Shape::Entries(inner) => {
      let (Value::Object(new), Value::Object(old)) = (new, old) else { return };
      for (key, value) in new.iter_mut() {
        if let Some(kept) = old.get(key) {
          carry_unknown(value, kept, inner);
        }
      }
    }
    Shape::Items(identity, inner) => {
      let (Value::Array(new), Value::Array(old)) = (new, old) else { return };
      carry_items(new, old, identity, inner);
    }
  }
}

/// Pairs the entries of two lists and carries the unknown fields of each pair.
fn carry_items(new: &mut [Value], old: &[Value], identity: &[&str], shape: &Shape) {
  // What tells an entry apart: its identity fields, or everything this build knows about it.
  let mark = |item: &Value| -> Value {
    match (identity.is_empty(), item) {
      (false, Value::Object(fields)) => {
        Value::Object(identity.iter().filter_map(|&key| Some((key.to_owned(), fields.get(key)?.clone()))).collect::<Map<_, _>>())
      }
      _ => known_part(item, shape),
    }
  };
  let marks: Vec<Value> = old.iter().map(mark).collect();
  let mut used = vec![false; old.len()];
  let mut partners: Vec<Option<usize>> = new
    .iter()
    .map(|item| {
      let wanted = mark(item);
      let found = (0..old.len()).find(|&at| !used[at] && marks[at] == wanted)?;
      used[found] = true;
      Some(found)
    })
    .collect();
  // In a list of the same length an entry without a partner was renamed or edited where it stands.
  if new.len() == old.len() {
    for (at, partner) in partners.iter_mut().enumerate() {
      if partner.is_none() && !used[at] {
        (*partner, used[at]) = (Some(at), true);
      }
    }
  }
  for (item, partner) in new.iter_mut().zip(partners) {
    if let Some(at) = partner {
      carry_unknown(item, &old[at], shape);
    }
  }
}

/// A value without the fields `shape` does not know.
fn known_part(value: &Value, shape: &Shape) -> Value {
  match (shape, value) {
    (Shape::Same(inner), _) => known_part(value, inner),
    (Shape::Fields(fields), Value::Object(object)) => Value::Object(
      fields.iter().filter_map(|(name, inner)| Some(((*name).to_owned(), known_part(object.get(*name)?, inner)))).collect::<Map<_, _>>(),
    ),
    _ => value.clone(),
  }
}
