//! The text a preview draws, copied out of the editor's buffer only when the buffer changed.

use gpui_kit::base::input::Rope;
use gpui_kit::SharedString;

/// One copy of a buffer's text, with the version of the buffer it was made from.
pub struct PreviewText {
  /// The buffer as it was copied. Holding it keeps its parts from being changed or reused in place.
  source: Rope,
  /// The copy. Handing the renderer this same allocation again tells it nothing changed, without comparing the text.
  text: SharedString,
}

// Reading through the slot keeps one copy at most per preview.
impl PreviewText {
  /// The text of `buffer`: the copy in `slot` while the buffer is the one it was made from, else a new copy that replaces it.
  pub fn read(slot: &mut Option<Self>, buffer: &Rope) -> SharedString {
    if let Some(cached) = slot.as_ref().filter(|cached| same_storage(&cached.source, buffer)) {
      return cached.text.clone();
    }
    let text = SharedString::from(buffer.to_string());
    *slot = Some(Self { source: buffer.clone(), text: text.clone() });
    text
  }

  /// How many bytes of text the copy holds.
  pub fn byte_len(&self) -> usize {
    self.text.len()
  }
}

/// Whether two ropes are made of the very same pieces of memory. An edit gives the parts it touches new memory, so this answers
/// "unchanged" by looking at a few hundred addresses at the preview's size limit instead of at every byte.
fn same_storage(first: &Rope, second: &Rope) -> bool {
  let pieces = |rope| Rope::chunks(rope).map(|chunk| (chunk.as_ptr(), chunk.len()));
  first.len() == second.len() && pieces(first).eq(pieces(second))
}
