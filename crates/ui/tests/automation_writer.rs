//! The requests that write an automation's fields and the reading of the answers.

use ws_ui::automation_writer::{answer, request, Field};

/// With nothing typed there is nothing to work from.
#[test]
fn nothing_is_asked_while_both_fields_are_empty() {
  assert_eq!(request(Field::Name, " ", "\n"), None);
  assert_eq!(request(Field::Instructions, "", ""), None);
}

/// One written field is enough to ask for the other.
#[test]
fn either_field_can_be_written_from_the_other() {
  assert!(request(Field::Instructions, "Triage issues", "").unwrap().contains("Triage issues"));
  assert!(request(Field::Name, "", "look at open issues").unwrap().contains("look at open issues"));
}

/// Words around a name, quotes and length are cut away.
#[test]
fn a_name_is_one_bare_line() {
  assert_eq!(answer(Field::Name, "Here it is:\n\n\"Triage open issues.\"\n").as_deref(), Some("Triage open issues"));
  assert_eq!(answer(Field::Name, &"a".repeat(200)).map(|name| name.len()), Some(80));
}

/// Only a fence around the whole answer is removed.
#[test]
fn instructions_keep_their_lines_and_lose_an_outer_fence() {
  assert_eq!(answer(Field::Instructions, "```text\nFirst.\nSecond.\n```\n").as_deref(), Some("First.\nSecond."));
  assert_eq!(answer(Field::Instructions, "Run:\n```\nls\n```").as_deref(), Some("Run:\n```\nls\n```"));
  assert_eq!(answer(Field::Instructions, "  \n"), None);
}
