//! Finding text in the editor's buffer piece by piece, so that a search never copies the whole document.

use gpui_kit::base::input::Rope;

/// Hands `visit` overlapping windows of `buffer` from the byte `from` to `to`, each with the offset it starts at, until it answers
/// `false`. A window holds one piece of the buffer and the end of the one before, so a match across two pieces is in one window.
fn windows(buffer: &Rope, from: usize, to: usize, needle: usize, mut visit: impl FnMut(usize, &str) -> bool) {
  let mut window = String::new();
  let mut base = from;
  for chunk in buffer.slice(from..to).chunks() {
    window.push_str(chunk);
    if !visit(base, &window) {
      return;
    }
    // Keep only what a match that continues in the next piece could start in.
    let mut cut = window.len().saturating_sub(needle.saturating_sub(1));
    while !window.is_char_boundary(cut) {
      cut -= 1;
    }
    window.drain(..cut);
    base += cut;
  }
}

/// Where `needle` first occurs at or after the byte `from`, which is on a character boundary.
pub(crate) fn find(buffer: &Rope, needle: &str, from: usize) -> Option<usize> {
  let mut found = None;
  windows(buffer, from, buffer.len(), needle.len(), |base, window| {
    found = window.find(needle).map(|index| base + index);
    found.is_none()
  });
  found
}

/// Where `needle` last occurs entirely before the byte `before`, which is on a character boundary.
pub(crate) fn rfind(buffer: &Rope, needle: &str, before: usize) -> Option<usize> {
  let mut found = None;
  windows(buffer, 0, before, needle.len(), |base, window| {
    if let Some(index) = window.rfind(needle) {
      found = Some(base + index);
    }
    true
  });
  found
}
