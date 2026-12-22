//! Whether the message list of a conversation keeps its end in view.

/// Decides it from where the list was scrolled at the last drawing and where it is now. Offsets are 0 at the start and negative further
/// down, and `max` is how far the list can go. At the end the list follows again; a move toward the start is the user reading back and
/// stops it. Content that only grows leaves the offset alone, so it keeps being followed.
pub(crate) fn follows_end(following: bool, last: f32, now: f32, max: f32) -> bool {
  // Checked first: content that shrinks also moves the offset toward the start, but leaves it at the end.
  if max + now <= 1. {
    true
  } else if now > last + 0.5 {
    false
  } else {
    following
  }
}
