//! Which changes wait for the commit at the end of a turn.

#[path = "../src/turn_files.rs"]
mod turn_files;

use std::path::Path;
use turn_files::TurnParts;
use ws_git::Part;

/// A change of a file; what it holds does not matter here.
fn part(file: &str) -> Part {
  Part { file: file.into(), before: None, after: None }
}

/// Changes made while a commit runs wait for the next one, and those of a commit that failed are offered again.
#[test]
fn changes_wait_until_a_commit_took_them() {
  let mut parts = TurnParts::default();
  parts.add(vec![part("a.rs"), part("b.rs")]);
  let taken = parts.pending();
  parts.add(vec![part("b.rs")]);
  assert_eq!(parts.pending().len(), 3, "nothing is committed yet");
  parts.committed(&taken);
  assert_eq!(parts.pending(), [part("b.rs")]);
  assert!(parts.holds(Path::new("/project/b.rs")) && !parts.holds(Path::new("/project/a.rs")));
}

/// A removal whose file came back is not committed; other changes of that file and of others still are.
#[test]
fn a_removal_that_was_undone_leaves_the_commit() {
  let mut parts = TurnParts::default();
  let held = git2::Oid::from_str("1111111111111111111111111111111111111111").unwrap();
  let removal = Part { before: Some((held, 0o100644)), ..part("a.rs") };
  parts.add(vec![removal.clone(), part("b.rs")]);
  assert_eq!(parts.retract(std::slice::from_ref(&removal)), [removal]);
  assert_eq!(parts.pending(), [part("b.rs")]);
}
