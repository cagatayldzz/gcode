//! The marks that stand in a message box for long pastes.

#[path = "../src/pasted.rs"]
mod pasted;

use pasted::{expanded, filed, folded, is_long, keep};

/// A text of `count` numbered lines.
fn lines(count: usize) -> String {
  (1..=count).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n")
}

/// Only what does not fit in the box is folded.
#[test]
fn a_short_paste_is_typed_as_it_is() {
  assert!(!is_long(&lines(8)));
  assert!(is_long(&lines(9)));
  assert!(is_long(&"a".repeat(2001)));
}

/// A mark says how much it stands for and is replaced by exactly that when the message is sent.
#[test]
fn a_mark_is_opened_into_the_pasted_text() {
  let mut kept = Vec::new();
  let first = keep(&lines(561).replace('\n', "\r\n"), &mut kept);
  let second = keep(&"a".repeat(3000), &mut kept);
  assert_eq!(first, "[Pasted text #1 +561 lines]");
  assert_eq!(second, "[Pasted text #2 +3000 chars]");
  assert_eq!(keep(&lines(561), &mut kept), first);
  assert_eq!(expanded(&format!("see {first}."), &kept), format!("see {}.", lines(561)));
}

/// Marks typed by hand, changed marks and marks inside a pasted text stay as written.
#[test]
fn only_exact_marks_are_opened_once() {
  let mut kept = vec![format!("{}\n[Pasted text #1 +10 lines]", lines(9))];
  assert_eq!(expanded("[Pasted text #1 +10 lines]", &kept), kept[0]);
  let typed = "[Pasted text #0 +1 lines] [Pasted text #1 +3 lines] [Pasted text #7 +9 lines] [Pasted text #";
  assert_eq!(expanded(typed, &kept), typed);
  kept.clear();
  assert_eq!(expanded("[Pasted text #1 +10 lines]", &kept), "[Pasted text #1 +10 lines]");
}

/// A message taken back shows its pastes as marks again, and an unknown long one is folded whole.
#[test]
fn a_message_put_back_is_folded_again() {
  let mut kept = Vec::new();
  let mark = keep(&lines(20), &mut kept);
  assert_eq!(folded(&format!("fix this:\n{}", lines(20)), &mut kept), format!("fix this:\n{mark}"));
  let unknown = format!("older\n{}", lines(30));
  let folded_whole = folded(&unknown, &mut kept);
  assert_eq!(folded_whole, "[Pasted text #2 +31 lines]");
  assert_eq!(expanded(&folded_whole, &kept), unknown);
}

/// Only a very long paste leaves the message: it is saved whole and the message names the file and how it begins.
#[test]
fn a_very_long_paste_is_sent_as_a_file() {
  let (short, long) = (lines(40), format!("{}\n", lines(5000)));
  let kept = vec![short.clone(), long.clone()];
  let mut saved = Vec::new();
  // Trimmed, as a message is before it is sent.
  let message = format!("{short}\nfix this:\n{long}").trim_end().to_string();
  let (sent, failure) = filed(message, &kept, |text| {
    saved.push(text.to_string());
    Ok("/data/attachments/1-pasted.txt".into())
  });
  assert!(failure.is_none());
  assert_eq!(saved, [long]);
  assert!(sent.starts_with(&format!("{short}\nfix this:\n[A pasted text of 5000 lines")), "{sent}");
  assert!(sent.contains("`/data/attachments/1-pasted.txt`"));
  assert!(sent.ends_with("line 1\nline 2\nline 3\n…]"), "{sent}");
}

/// A paste that cannot be saved is sent as it is, and the reason is handed back.
#[test]
fn a_paste_that_cannot_be_saved_stays_in_the_message() {
  let long = lines(5000);
  let (sent, failure) = filed(long.clone(), std::slice::from_ref(&long), |_| Err(std::io::Error::other("full")));
  assert_eq!(sent, long);
  assert_eq!(failure.map(|error| error.to_string()).as_deref(), Some("full"));
}
