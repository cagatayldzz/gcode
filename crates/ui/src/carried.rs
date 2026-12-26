//! Copying from a message box and pasting into another one with what is attached: the marks in the copied words name pictures and
//! long pastes of the box they came from, so the clipboard carries those along. Other programs get the plain words.

use crate::{attachment_marks, pasted};
use gpui_kit::ClipboardItem;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What goes beside the words on the clipboard.
#[derive(Serialize, Deserialize)]
struct Carried {
  /// The words as they stood in the box, with their marks.
  marked: String,
  /// The attachments of that box, in the order of their numbers.
  attachments: Vec<PathBuf>,
  /// The long pastes of that box, in the order of their numbers.
  pasted: Vec<String>,
}

/// The clipboard for `words` of a box with these attachments and long pastes. `None` when no mark in them names one, so that they
/// are copied as any text.
pub fn copied(words: &str, attachments: &[PathBuf], kept: &[String]) -> Option<ClipboardItem> {
  let plain = pasted::expanded(words, kept);
  let attached = attachment_marks::find(words).iter().any(|mark| mark.number <= attachments.len());
  if !attached && plain == words {
    return None;
  }
  let carried = Carried { marked: words.to_string(), attachments: attachments.to_vec(), pasted: kept.to_vec() };
  Some(ClipboardItem::new_string_with_json_metadata(plain, carried))
}

/// What to type for a paste that carries attachments: they join `attachments` and `kept`, and the marks take their numbers there.
/// The mark of a file that is gone is left out. `None` for any other paste.
pub fn received(clipboard: &ClipboardItem, attachments: &mut Vec<PathBuf>, kept: &mut Vec<String>) -> Option<String> {
  let carried: Carried = serde_json::from_str(clipboard.metadata()?).ok()?;
  let words = attachment_marks::renumbered(&carried.marked, |number| {
    let path = carried.attachments.get(number.checked_sub(1)?).filter(|path| path.exists())?;
    let at = attachments.iter().position(|known| known == path).unwrap_or_else(|| {
      attachments.push(path.clone());
      attachments.len() - 1
    });
    Some(at + 1)
  });
  Some(pasted::replaced(&words, &carried.pasted, |text| pasted::keep(text, kept)))
}
