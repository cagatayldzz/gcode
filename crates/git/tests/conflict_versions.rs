//! Checks the three versions of conflicted files (content, add/add, delete/modify, binary) and the count of unresolved blocks.

use std::{fs, path::PathBuf};
use ws_git::{conflict_versions, start_merge, unresolved_conflicts, ConflictKind, MergeOutcome};

fn repository(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-git-versions-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Ada").unwrap();
  config.set_str("user.email", "ada@example.com").unwrap();
  dir
}

fn commit_files(dir: &std::path::Path, files: &[(&str, &[u8])], removed: &[&str], message: &str, seconds: i64) {
  for (file, bytes) in files {
    fs::write(dir.join(file), bytes).unwrap();
  }
  for file in removed {
    fs::remove_file(dir.join(file)).unwrap();
  }
  let repository = git2::Repository::open(dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.update_all(["*"], None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::new("Ada", "ada@example.com", &git2::Time::new(seconds, 0)).unwrap();
  let parent = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  repository.commit(Some("HEAD"), &signature, &signature, message, &tree, &parent.iter().collect::<Vec<_>>()).unwrap();
}

#[test]
fn content_delete_modify_add_add_and_binary_conflicts_report_their_versions() {
  let dir = repository("kinds");
  commit_files(&dir, &[("text.txt", b"base\n"), ("gone.txt", b"base\n"), ("bin.dat", &[0, 1, 2, 0])], &[], "base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_files(
    &dir,
    &[("text.txt", b"theirs\n"), ("gone.txt", b"changed\n"), ("bin.dat", &[0, 9, 9, 0]), ("both.txt", b"theirs\n")],
    &[],
    "other",
    2_000,
  );
  ws_git::switch_branch(&dir, "main").unwrap();
  commit_files(&dir, &[("text.txt", b"ours\n"), ("bin.dat", &[0, 7, 7, 0]), ("both.txt", b"ours\n")], &["gone.txt"], "main", 3_000);
  let MergeOutcome::Conflicted(state) = start_merge(&dir, "other", "main").unwrap() else { panic!("expected conflicts") };
  assert_eq!(state.files.len(), 4);

  let text = conflict_versions(&dir, "text.txt").unwrap();
  assert_eq!(
    (text.kind, text.base.as_deref(), text.ours.as_deref(), text.theirs.as_deref()),
    (ConflictKind::BothModified, Some("base\n"), Some("ours\n"), Some("theirs\n"))
  );
  let gone = conflict_versions(&dir, "gone.txt").unwrap();
  assert_eq!((gone.kind, gone.ours, gone.theirs.as_deref()), (ConflictKind::DeletedByUs, None, Some("changed\n")));
  let both = conflict_versions(&dir, "both.txt").unwrap();
  assert_eq!((both.kind, both.base), (ConflictKind::AddedByBoth, None));
  let binary = conflict_versions(&dir, "bin.dat").unwrap();
  assert!(binary.binary && binary.ours.is_none() && binary.theirs.is_none());
  assert!(conflict_versions(&dir, "missing.txt").is_err());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn overlapping_and_half_edited_blocks_still_count_as_unresolved() {
  let two = "a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> other\nb\n<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> other\n";
  assert_eq!(unresolved_conflicts(two), 2);
  // The user deleted the separator and the closing marker but left the opening one.
  assert_eq!(unresolved_conflicts("a\n<<<<<<< HEAD\nx\ny\n"), 1);
  assert_eq!(unresolved_conflicts("all resolved\n"), 0);
}
