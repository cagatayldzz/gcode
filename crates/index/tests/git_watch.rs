//! Which changes of a Git folder outside the project can change what the project shows.

use std::path::Path;
use ws_index::git_state;

#[test]
fn a_linked_worktree_cares_for_its_own_folder_and_what_the_worktrees_share() {
  let (common, own) = (Path::new("/repo/.git"), Path::new("/repo/.git/worktrees/mine"));
  for seen in ["worktrees/mine/index", "worktrees/mine/HEAD", "refs/heads/main", "packed-refs", "config", "info/exclude"] {
    assert!(git_state(common, own, &common.join(seen)), "{seen}");
  }
  for unseen in ["worktrees/other/index", "index", "HEAD", "objects/ab/cdef", "logs/HEAD", "worktrees/mine/index.lock"] {
    assert!(!git_state(common, own, &common.join(unseen)), "{unseen}");
  }
  assert!(!git_state(common, own, Path::new("/elsewhere/index")));
}

#[test]
fn a_git_folder_of_one_working_tree_counts_its_index() {
  let folder = Path::new("/super/.git/modules/part");
  assert!(git_state(folder, folder, &folder.join("index")));
}
