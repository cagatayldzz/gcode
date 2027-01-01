//! The order of the branches a picker shows above its other groups.

/// Takes the pinned branches out of `entries`: they come first, in the order they were pinned, and the rest keep theirs.
pub fn split_pinned<T>(entries: Vec<T>, name: impl Fn(&T) -> &str, pinned: &[String]) -> (Vec<T>, Vec<T>) {
  let place = |entry: &T| pinned.iter().position(|pin| pin == name(entry));
  let (mut found, rest): (Vec<T>, Vec<T>) = entries.into_iter().partition(|entry| place(entry).is_some());
  found.sort_by_key(|entry| place(entry));
  (found, rest)
}
