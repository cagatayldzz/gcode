//! Quotes in a message.

#[path = "../src/chat/cite.rs"]
mod cite;

use cite::{compose, parts, Cite, Part};

/// Each quote goes before the typed text, with its comment under it.
#[test]
fn quotes_and_comments_are_written_before_the_message() {
  let cites = [Cite { quote: "one\ntwo".into(), comment: "why?".into() }, Cite { quote: "three".into(), comment: String::new() }];
  assert_eq!(compose(&cites, "and this"), "> one\n> two\n\nwhy?\n\n> three\n\nand this");
  assert_eq!(compose(&cites[1..], ""), "> three");
}

/// A sent message is read back as quotes and words, in order.
#[test]
fn a_sent_message_is_split_into_quotes_and_words() {
  let found = parts("> one\n> two\n\nwhy?\n\n> three\n\nand this");
  let expected = [Part::Quote("one\ntwo".into()), Part::Words("why?".into()), Part::Quote("three".into()), Part::Words("and this".into())];
  assert_eq!(found, expected);
}
