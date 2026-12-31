//! Snapshots of the working tree, putting files back from them, and the cleanup of merged branches.

use std::{fs, path::Path, process::Command};

mod common;

/// Runs Git in `folder` and gives what it printed.
fn git(folder: &Path, args: &[&str]) -> String {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  let output = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Changed, new and removed files go back; what was not asked for, the index and HEAD stay.
#[test]
fn only_the_named_files_go_back_to_the_checkpoint() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  for name in ["kept", "edited", "removed", "other"] {
    fs::write(root.join(name), "committed\n").unwrap();
  }
  git(&root, &["add", "--all"]);
  git(&root, &["commit", "-m", "First"]);
  fs::write(root.join("edited"), "before the turn\n").unwrap();
  fs::write(root.join("untracked"), "before the turn\n").unwrap();
  let status = git(&root, &["status", "--porcelain"]);
  ws_git::take_checkpoint(&root, "refs/test/checkpoints/a/0").unwrap();
  // Taking it changes nothing the user sees.
  assert_eq!(git(&root, &["status", "--porcelain"]), status);
  assert_eq!(git(&root, &["log", "--format=%s", "--branches"]), "First");

  for name in ["edited", "untracked", "other", "added"] {
    fs::write(root.join(name), "after the turn\n").unwrap();
  }
  fs::remove_file(root.join("removed")).unwrap();
  let files: Vec<_> = ["edited", "untracked", "added", "removed", "kept"].iter().map(|name| folder.path().join(name)).collect();
  let changed = ws_git::restore_checkpoint(&root, "refs/test/checkpoints/a/0", &files).unwrap().changed;
  assert_eq!(changed, files[..4]);
  assert_eq!(fs::read_to_string(root.join("edited")).unwrap(), "before the turn\n");
  assert_eq!(fs::read_to_string(root.join("untracked")).unwrap(), "before the turn\n");
  assert_eq!(fs::read_to_string(root.join("removed")).unwrap(), "committed\n");
  assert!(!root.join("added").exists());
  assert_eq!(fs::read_to_string(root.join("other")).unwrap(), "after the turn\n");

  ws_git::drop_checkpoints(&root, "refs/test/checkpoints/a/").unwrap();
  assert!(ws_git::restore_checkpoint(&root, "refs/test/checkpoints/a/0", &files).is_err());
}

/// A repository whose checkpoint has `first/a` and `second/b` as "old", both now "new", and `b` staged as "staged".
#[cfg(unix)]
fn two_changed_files() -> (tempfile::TempDir, std::path::PathBuf, Vec<std::path::PathBuf>) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  for name in ["first/a", "second/b"] {
    fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
    fs::write(root.join(name), "old\n").unwrap();
  }
  git(&root, &["add", "--all"]);
  git(&root, &["commit", "-m", "First"]);
  ws_git::take_checkpoint(&root, CHECKPOINT).unwrap();
  fs::write(root.join("second/b"), "staged\n").unwrap();
  git(&root, &["add", "second/b"]);
  for name in ["first/a", "second/b"] {
    fs::write(root.join(name), "new\n").unwrap();
  }
  let files = vec![root.join("first/a"), root.join("second/b")];
  (folder, root, files)
}

/// The checkpoint of the tests that need only one.
const CHECKPOINT: &str = "refs/test/checkpoints/a/0";

/// Lets a folder be written to, or not, which makes replacing a file in it fail.
#[cfg(unix)]
fn writable(folder: &Path, writable: bool) {
  use std::os::unix::fs::PermissionsExt;
  fs::set_permissions(folder, fs::Permissions::from_mode(if writable { 0o755 } else { 0o555 })).unwrap();
}

/// What `first/a` and `second/b` hold.
#[cfg(unix)]
fn contents(root: &Path) -> [String; 2] {
  ["first/a", "second/b"].map(|name| fs::read_to_string(root.join(name)).unwrap())
}

/// A failure at the second file rolls the first back, and each attempt keeps a recovery point of its own.
#[cfg(unix)]
#[test]
fn a_failed_restore_leaves_the_files_as_they_were() {
  let (_folder, root, files) = two_changed_files();
  let staged = git(&root, &["ls-files", "--stage"]);
  writable(&root.join("second"), false);
  let failed = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap_err();
  let again = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap_err();
  writable(&root.join("second"), true);
  assert!(failed.reason.starts_with("second/b: "), "{}", failed.reason);
  assert!(failed.left.is_empty(), "{:?}", failed.left);
  assert_eq!(contents(&root), ["new\n", "new\n"]);
  assert_ne!(failed.recovery.unwrap(), again.recovery.unwrap());
  assert_eq!(git(&root, &["ls-files", "--stage"]), staged);
}

/// A file that cannot be rolled back is named, and its content from before the attempt survives a second attempt.
#[cfg(unix)]
#[test]
fn what_cannot_be_rolled_back_is_named_and_recovered() {
  let (_folder, root, files) = two_changed_files();
  let staged = git(&root, &["ls-files", "--stage"]);
  // Writing `second/b` takes away the right to replace `first/a`, which was written just before, and then fails.
  let filter = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lock_and_fail.sh");
  fs::write(root.join(".git/info/attributes"), "second/b filter=broken\n").unwrap();
  git(&root, &["config", "filter.broken.clean", "cat"]);
  git(&root, &["config", "filter.broken.smudge", &format!("sh '{}'", filter.display())]);
  git(&root, &["config", "filter.broken.required", "true"]);
  let failed = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap_err();
  assert_eq!(failed.left.iter().map(|(file, _)| file).collect::<Vec<_>>(), [&files[0]]);
  assert_eq!(fs::read_to_string(&files[0]).unwrap(), "old\n");
  let recovery = failed.recovery.unwrap();

  writable(&root.join("first"), true);
  git(&root, &["config", "--unset", "filter.broken.smudge"]);
  git(&root, &["config", "--unset", "filter.broken.required"]);
  ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap();
  assert_eq!(contents(&root), ["old\n", "old\n"]);
  ws_git::recover_files(&root, &recovery).unwrap();
  assert_eq!(contents(&root), ["new\n", "new\n"]);
  assert_eq!(git(&root, &["ls-files", "--stage"]), staged);
}

/// An undo that fails changes nothing and can be run again.
#[cfg(unix)]
#[test]
fn a_failed_undo_keeps_its_recovery_point() {
  let (_folder, root, files) = two_changed_files();
  let staged = git(&root, &["ls-files", "--stage"]);
  let recovery = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap().recovery.unwrap();
  writable(&root.join("second"), false);
  let failed = ws_git::recover_files(&root, &recovery).unwrap_err();
  writable(&root.join("second"), true);
  assert!(failed.left.is_empty(), "{:?}", failed.left);
  assert_eq!(contents(&root), ["old\n", "old\n"]);
  assert_eq!(ws_git::recover_files(&root, &recovery).unwrap().changed, files);
  assert_eq!(contents(&root), ["new\n", "new\n"]);
  assert_eq!(git(&root, &["ls-files", "--stage"]), staged);
}

/// Recovery gives back the exact bytes, also of ignored files, of files that were not there and across a file that became a folder.
#[test]
fn recovery_gives_back_exactly_what_a_restore_replaced() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  git(&root, &["config", "core.autocrlf", "true"]);
  fs::write(root.join(".gitignore"), "ignored\n").unwrap();
  fs::write(root.join("kind"), "a file then\n").unwrap();
  ws_git::take_checkpoint(&root, "refs/test/checkpoints/a/0").unwrap();
  fs::remove_file(root.join("kind")).unwrap();
  fs::create_dir(root.join("kind")).unwrap();
  fs::write(root.join("kind/inside"), "mixed\r\nendings\n").unwrap();
  fs::write(root.join("ignored"), "only copy\n").unwrap();

  let files: Vec<_> = ["kind", "kind/inside", "ignored"].iter().map(|name| root.join(name)).collect();
  let recovery = ws_git::restore_checkpoint(&root, "refs/test/checkpoints/a/0", &files).unwrap().recovery.unwrap();
  assert!(root.join("kind").is_file() && !root.join("ignored").exists());
  ws_git::recover_files(&root, &recovery).unwrap();
  assert_eq!(fs::read(root.join("kind/inside")).unwrap(), b"mixed\r\nendings\n");
  assert_eq!(fs::read_to_string(root.join("ignored")).unwrap(), "only copy\n");
}

/// A repository with a committed `tracked.log` although `*.log` is ignored, and ignored files that no checkpoint saves.
fn with_ignored_files() -> (tempfile::TempDir, std::path::PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  fs::write(root.join(".gitignore"), "local.txt\n*.log\nbuild/\n").unwrap();
  fs::write(root.join("tracked.log"), "committed\n").unwrap();
  git(&root, &["add", ".gitignore"]);
  git(&root, &["add", "--force", "tracked.log"]);
  git(&root, &["commit", "-m", "First"]);
  fs::create_dir_all(root.join("build")).unwrap();
  fs::create_dir_all(root.join("logs")).unwrap();
  for name in ["local.txt", "build/output", "logs/old.log"] {
    fs::write(root.join(name), "local\n").unwrap();
  }
  (folder, root)
}

/// Restoring and undoing leave ignored files alone and name them, while tracked and newly created files still revert.
#[test]
fn files_the_checkpoint_did_not_save_are_kept_through_restore_and_undo() {
  let (_folder, root) = with_ignored_files();
  ws_git::take_checkpoint(&root, CHECKPOINT).unwrap();
  assert_eq!(git(&root, &["ls-tree", "-r", "--name-only", CHECKPOINT]), ".gitignore\ntracked.log");

  let kept = ["local.txt", "build/output", "build/later", "logs/old.log"];
  // `logs` holds only ignored files without being ignored itself, so what is new in it is still known to be new.
  let reverted = ["tracked.log", "added", "logs/added", "later.log"];
  for name in kept.iter().chain(&reverted) {
    fs::write(root.join(name), "after the turn\n").unwrap();
  }
  // The turn also stops ignoring the file, which must not make it look new.
  fs::write(root.join(".gitignore"), "build/\n").unwrap();
  let files: Vec<_> = kept.iter().chain(&reverted).map(|name| root.join(name)).collect();

  let preview = ws_git::preview_restore(&root, CHECKPOINT, &files).unwrap();
  assert_eq!(preview.skipped, ["build/later", "build/output", "local.txt", "logs/old.log"].map(std::path::PathBuf::from));
  assert_eq!(preview.files.len(), reverted.len());

  let restored = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap();
  assert_eq!(restored.skipped, files[..4]);
  assert_eq!(restored.changed, files[4..]);
  assert_eq!(fs::read_to_string(root.join("tracked.log")).unwrap(), "committed\n");
  assert!(["added", "logs/added", "later.log"].iter().all(|name| !root.join(name).exists()));
  assert!(kept.iter().all(|name| fs::read_to_string(root.join(name)).unwrap() == "after the turn\n"));

  ws_git::recover_files(&root, &restored.recovery.unwrap()).unwrap();
  for name in kept.iter().chain(&reverted) {
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "after the turn\n", "{name}");
  }
}

/// Git's own files, the files of a repository inside this one and files outside it are never removed.
#[test]
fn paths_outside_the_snapshot_are_not_removed() {
  let (_folder, root) = with_ignored_files();
  let inner = root.join("inner");
  fs::create_dir(&inner).unwrap();
  git(&inner, &["init"]);
  fs::write(inner.join("file"), "inner\n").unwrap();
  git(&inner, &["add", "file"]);
  git(&inner, &["commit", "-m", "Inner"]);
  ws_git::take_checkpoint(&root, CHECKPOINT).unwrap();

  let outside = tempfile::NamedTempFile::new().unwrap();
  let mut files = vec![root.join(".git/config"), inner.join("file"), outside.path().to_path_buf()];
  // Where the file system takes another spelling for the same file, the file is not removed under that spelling either.
  if root.join("TRACKED.LOG").exists() {
    files.push(root.join("TRACKED.LOG"));
  }
  let restored = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap();
  assert!(restored.changed.is_empty(), "{:?}", restored.changed);
  assert_eq!(restored.skipped.len(), files.len());
  assert!(files.iter().all(|file| file.exists()));
}

/// A checkpoint that recorded nothing about what it left out does not authorize removing anything.
#[test]
fn a_checkpoint_without_a_record_removes_nothing() {
  let (_folder, root) = with_ignored_files();
  git(&root, &["update-ref", CHECKPOINT, "HEAD"]);
  fs::write(root.join("tracked.log"), "after the turn\n").unwrap();
  fs::write(root.join("added"), "after the turn\n").unwrap();
  let files = [root.join("local.txt"), root.join("added"), root.join("tracked.log")];
  let restored = ws_git::restore_checkpoint(&root, CHECKPOINT, &files).unwrap();
  assert_eq!(restored.changed, files[2..]);
  assert_eq!(restored.skipped, files[..2]);
  assert!(root.join("local.txt").exists() && root.join("added").exists());
}

/// A tree of the checkpoint that cannot be read stops the restore instead of counting as a missing file.
#[test]
fn a_damaged_checkpoint_removes_nothing() {
  let (_folder, root) = with_ignored_files();
  fs::create_dir(root.join("folder")).unwrap();
  fs::write(root.join("folder/file"), "before the turn\n").unwrap();
  ws_git::take_checkpoint(&root, CHECKPOINT).unwrap();
  let tree = git(&root, &["rev-parse", &format!("{CHECKPOINT}:folder")]);
  fs::remove_file(root.join(".git/objects").join(&tree[..2]).join(&tree[2..])).unwrap();
  let files = [root.join("folder/file")];
  assert!(ws_git::restore_checkpoint(&root, CHECKPOINT, &files).is_err());
  assert!(ws_git::preview_restore(&root, CHECKPOINT, &files).is_err());
  assert_eq!(fs::read_to_string(&files[0]).unwrap(), "before the turn\n");
}

/// A branch is removed once the base on the remote has its work, and not before.
#[test]
fn only_a_merged_branch_is_cleaned_up() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init", "--initial-branch=main"]);
  git(&root, &["commit", "--allow-empty", "-m", "First"]);
  git(&root, &["switch", "-c", "work-1"]);
  fs::write(root.join("file"), "work\n").unwrap();
  git(&root, &["add", "--all"]);
  git(&root, &["commit", "-m", "Work"]);
  git(&root, &["switch", "main"]);
  git(&root, &["update-ref", "refs/remotes/origin/main", "main"]);
  assert!(!ws_git::delete_merged_branch(&root, "work-1", "main").unwrap());
  git(&root, &["update-ref", "refs/remotes/origin/main", "work-1"]);
  assert!(ws_git::delete_merged_branch(&root, "work-1", "main").unwrap());
  assert!(!ws_git::has_branch(&root, "work-1"));
}
