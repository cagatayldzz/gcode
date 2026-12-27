//! The rules for changing the notes of a project.

use serde_json::json;
use ws_notebook::{Note, Notebook};

/// A notebook with one note.
fn book(id: &str, title: &str, text: &str) -> Notebook {
  Notebook { notes: vec![Note { id: id.into(), title: title.into(), text: text.into(), pinned: false, updated: 1 }] }
}

/// The second of two writers is told, and what the first wrote stays.
#[test]
fn a_second_writer_gets_a_conflict() {
  let mut book = book("a", "Plan", "old");
  let seen = book.notes[0].revision();
  book.edit("a", &seen, "Plan", "first", 2).unwrap();
  let conflict = book.edit("a", &seen, "Plan", "second", 3).unwrap_err();
  assert_eq!(conflict.current.unwrap().text, "first");
  assert!(book.delete("a", &seen).is_err());
  assert_eq!(book.notes[0].text, "first");
}

/// A request sent again after its answer was lost changes nothing, and deleting what is gone succeeds.
#[test]
fn repeating_a_change_does_no_harm() {
  let mut book = book("a", "Plan", "old");
  let seen = book.notes[0].revision();
  book.edit("a", &seen, "Plan", "new", 2).unwrap();
  assert_eq!(book.edit("a", &seen, "Plan", "new", 3).unwrap().updated, 2);
  let now = book.notes[0].revision();
  book.delete("a", &now).unwrap();
  book.delete("a", &now).unwrap();
  assert_eq!(book.edit("a", &now, "Plan", "again", 4).unwrap_err().current, None);
}

/// Pinning changes no words, so it does not stand in the way of an edit.
#[test]
fn pinning_keeps_the_revision() {
  let mut book = book("a", "Plan", "old");
  let seen = book.notes[0].revision();
  book.pin("a", true).unwrap();
  assert!(book.edit("a", &seen, "Plan", "new", 2).unwrap().pinned);
}

/// The search looks at titles and descriptions and puts pinned notes first.
#[test]
fn search_puts_pinned_notes_first() {
  let mut book = book("a", "Plan", "milk");
  book.insert(Note { id: "b".into(), title: "Milk".into(), pinned: false, ..Note::default() });
  book.pin("a", true);
  assert_eq!(book.search(" MILK ").iter().map(|note| note.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
  assert!(book.search("bread").is_empty());
}

/// A note saved before titles existed gets its first line as the title.
#[test]
fn an_old_note_is_split_into_title_and_description() {
  let book = Notebook::read(Some(json!({ "notes": [{ "id": "a", "text": "Old\nbody", "updated": 1 }] }))).unwrap();
  assert_eq!((book.notes[0].title.as_str(), book.notes[0].text.as_str()), ("Old", "body"));
}
