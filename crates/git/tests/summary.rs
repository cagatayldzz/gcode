//! Checks repository discovery, status summaries, paths, and working-tree diffs.

use std::{fs, path::PathBuf};
use ws_git::summary;

fn temp_dir(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-git-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

#[test]
fn a_folder_outside_a_repository_has_no_summary() {
  let dir = temp_dir("plain");
  assert_eq!(summary(&dir), None);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_repository_names_its_branch_and_counts_untracked_files() {
  let dir = temp_dir("fresh");
  git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  fs::write(dir.join("a.txt"), "a").unwrap();
  fs::write(dir.join("b.txt"), "b").unwrap();
  let found = summary(&dir).unwrap();
  assert_eq!((found.branch.as_str(), found.changed()), ("main", 2));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repository_names_come_from_the_last_url_segment() {
  use ws_git::repository_name;
  assert_eq!(repository_name("https://github.com/owner/project.git"), Some("project".into()));
  assert_eq!(repository_name("git@github.com:owner/project.git"), Some("project".into()));
  assert_eq!(repository_name(" https://github.com/owner/project/ "), Some("project".into()));
  assert_eq!(repository_name(""), None);
}

#[test]
fn a_created_project_is_a_repository_on_main_and_cannot_be_created_twice() {
  let parent = temp_dir("create");
  let path = ws_git::create_project(&parent, "demo").unwrap();
  assert_eq!(summary(&path).unwrap().branch, "main");
  assert!(ws_git::create_project(&parent, "demo").is_err());
  assert!(ws_git::create_project(&parent, "a/b").is_err());
  fs::remove_dir_all(parent).unwrap();
}

#[test]
fn cloning_copies_a_repository_and_reports_a_missing_one() {
  let parent = temp_dir("clone");
  let source = ws_git::create_project(&parent, "source").unwrap();
  let destination = parent.join("elsewhere");
  fs::create_dir_all(&destination).unwrap();
  let cloned = ws_git::clone(source.to_str().unwrap(), &destination, None).unwrap();
  assert_eq!(cloned, destination.join("source"));
  assert!(ws_git::clone(parent.join("missing").to_str().unwrap(), &destination, None).is_err());
  fs::remove_dir_all(parent).unwrap();
}

/// Clone progress is streamed and the checkout is complete when the operation returns.
#[test]
fn cloning_reports_progress_and_checks_out_the_repository() {
  let parent = tempfile::tempdir().unwrap();
  let source = ws_git::create_project(parent.path(), "source").unwrap();
  fs::write(source.join("example.txt"), "example\n").unwrap();
  let repository = git2::Repository::open(&source).unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(std::path::Path::new("example.txt")).unwrap();
  index.write().unwrap();
  let tree_id = index.write_tree().unwrap();
  let tree = repository.find_tree(tree_id).unwrap();
  let signature = git2::Signature::now("Example", "example@example.com").unwrap();
  repository.commit(Some("HEAD"), &signature, &signature, "Initial commit", &tree, &[]).unwrap();
  let destination = parent.path().join("clones");
  fs::create_dir(&destination).unwrap();
  let mut progress = Vec::new();
  let url = format!("file://{}", source.display());
  let cloned = ws_git::clone_with_progress(&url, &destination, None, |line| progress.push(line.to_owned())).unwrap();
  assert_eq!(fs::read_to_string(cloned.join("example.txt")).unwrap(), "example\n");
  assert!(progress.iter().any(|line| line.contains("Receiving objects")), "{progress:?}");
}

#[test]
fn changes_list_new_modified_and_deleted_files_with_a_diff_for_each() {
  use ws_git::{file_diff, ChangeKind};
  let dir = temp_dir("changes");
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  fs::write(dir.join("kept.txt"), "one\n").unwrap();
  fs::write(dir.join("gone.txt"), "bye\n").unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  repository.commit(Some("HEAD"), &signature, &signature, "first", &tree, &[]).unwrap();

  fs::write(dir.join("kept.txt"), "one\ntwo\n").unwrap();
  fs::remove_file(dir.join("gone.txt")).unwrap();
  fs::write(dir.join("fresh.txt"), "new\n").unwrap();

  let found = summary(&dir).unwrap();
  let kinds: Vec<_> = found.changes.iter().map(|change| (change.path.to_str().unwrap().to_string(), change.kind)).collect();
  assert_eq!(
    kinds,
    [("fresh.txt".to_string(), ChangeKind::New), ("gone.txt".to_string(), ChangeKind::Deleted), ("kept.txt".to_string(), ChangeKind::Modified)]
  );
  let patch = file_diff(&dir, std::path::Path::new("kept.txt")).unwrap();
  assert!(patch.contains("+two"), "{patch}");
  assert!(file_diff(&dir, std::path::Path::new("fresh.txt")).unwrap().contains("+new"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repositories_directly_inside_a_folder_are_found_by_name() {
  let parent = temp_dir("find");
  ws_git::create_project(&parent, "beta").unwrap();
  ws_git::create_project(&parent, "Alpha").unwrap();
  fs::create_dir_all(parent.join("plain-folder")).unwrap();
  fs::write(parent.join("a-file.txt"), "x").unwrap();
  let found: Vec<_> = ws_git::find_repositories(&parent).iter().map(|path| path.file_name().unwrap().to_str().unwrap().to_string()).collect();
  assert_eq!(found, ["Alpha", "beta"]);
  assert!(ws_git::find_repositories(&parent.join("missing")).is_empty());
  fs::remove_dir_all(parent).unwrap();
}

fn committed_repository(name: &str) -> PathBuf {
  let dir = temp_dir(name);
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  fs::write(dir.join("kept.txt"), "original").unwrap();
  fs::write(dir.join("other.txt"), "other").unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(std::path::Path::new("kept.txt")).unwrap();
  index.add_path(std::path::Path::new("other.txt")).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  repository.commit(Some("HEAD"), &signature, &signature, "first", &tree, &[]).unwrap();
  dir
}

#[test]
fn discarding_restores_a_modified_or_deleted_file_and_leaves_the_others_alone() {
  use ws_git::discard_changes;
  let dir = committed_repository("discard-tracked");
  fs::write(dir.join("kept.txt"), "edited").unwrap();
  fs::write(dir.join("other.txt"), "edited too").unwrap();
  discard_changes(&dir, std::path::Path::new("kept.txt")).unwrap();
  assert_eq!(fs::read_to_string(dir.join("kept.txt")).unwrap(), "original");
  assert_eq!(fs::read_to_string(dir.join("other.txt")).unwrap(), "edited too");

  fs::remove_file(dir.join("other.txt")).unwrap();
  discard_changes(&dir, std::path::Path::new("other.txt")).unwrap();
  assert_eq!(fs::read_to_string(dir.join("other.txt")).unwrap(), "other");
  assert_eq!(summary(&dir).unwrap().changed(), 0);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discarding_a_new_file_deletes_it_even_when_it_was_staged() {
  use ws_git::discard_changes;
  let dir = committed_repository("discard-new");
  fs::write(dir.join("fresh.txt"), "new").unwrap();
  fs::write(dir.join("staged.txt"), "new").unwrap();
  let repository = git2::Repository::open(&dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(std::path::Path::new("staged.txt")).unwrap();
  index.write().unwrap();

  discard_changes(&dir, std::path::Path::new("fresh.txt")).unwrap();
  discard_changes(&dir, std::path::Path::new("staged.txt")).unwrap();
  assert!(!dir.join("fresh.txt").exists());
  assert!(!dir.join("staged.txt").exists());
  assert_eq!(summary(&dir).unwrap().changed(), 0);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_changed_file_is_found_by_its_repository_relative_path() {
  let dir = committed_repository("workdir-file");
  let found = ws_git::workdir_file(&dir, std::path::Path::new("kept.txt")).unwrap();
  assert!(found.ends_with("kept.txt") && found.exists());
  fs::remove_dir_all(dir).unwrap();
}

fn configure_author(dir: &PathBuf) {
  let repository = git2::Repository::open(dir).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Test").unwrap();
  config.set_str("user.email", "test@example.com").unwrap();
}

#[test]
fn committing_takes_only_the_chosen_files() {
  use ws_git::commit;
  let dir = committed_repository("commit-chosen");
  configure_author(&dir);
  fs::write(dir.join("kept.txt"), "edited").unwrap();
  fs::write(dir.join("other.txt"), "edited too").unwrap();
  fs::write(dir.join("fresh.txt"), "new").unwrap();

  let id = commit(&dir, &[PathBuf::from("kept.txt"), PathBuf::from("fresh.txt")], "  Change two files ", "More about it").unwrap();
  assert_eq!(id.id.len(), 7);
  let found = summary(&dir).unwrap();
  let left: Vec<_> = found.changes.iter().map(|change| change.path.to_string_lossy().into_owned()).collect();
  assert_eq!(left, ["other.txt"]);

  let repository = git2::Repository::open(&dir).unwrap();
  let head = repository.head().unwrap().peel_to_commit().unwrap();
  assert_eq!(head.message().unwrap(), "Change two files\n\nMore about it");
  assert_eq!(head.parent_count(), 1);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_staged_but_not_chosen_stays_out_of_the_commit() {
  use ws_git::commit;
  let dir = committed_repository("commit-staged");
  configure_author(&dir);
  fs::write(dir.join("kept.txt"), "edited").unwrap();
  fs::write(dir.join("other.txt"), "edited too").unwrap();
  let repository = git2::Repository::open(&dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(std::path::Path::new("other.txt")).unwrap();
  index.write().unwrap();

  commit(&dir, &[PathBuf::from("kept.txt")], "Only one", "").unwrap();
  let head_tree = repository.head().unwrap().peel_to_tree().unwrap();
  let in_commit = head_tree.get_path(std::path::Path::new("other.txt")).unwrap().to_object(&repository).unwrap();
  assert_eq!(in_commit.as_blob().unwrap().content(), b"other");
  assert_eq!(summary(&dir).unwrap().changed(), 1);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn committing_handles_deleted_files_the_first_commit_and_bad_input() {
  use ws_git::commit;
  let dir = committed_repository("commit-edges");
  configure_author(&dir);
  fs::remove_file(dir.join("other.txt")).unwrap();
  commit(&dir, &[PathBuf::from("other.txt")], "Remove it", "").unwrap();
  assert_eq!(summary(&dir).unwrap().changed(), 0);
  assert!(commit(&dir, &[], "No files", "").is_err());
  assert!(commit(&dir, &[PathBuf::from("kept.txt")], "   ", "").is_err());
  assert!(commit(&dir, &[PathBuf::from("kept.txt")], "Nothing changed", "").is_err());

  let fresh = temp_dir("commit-first");
  git2::Repository::init_opts(&fresh, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  configure_author(&fresh);
  fs::write(fresh.join("a.txt"), "a").unwrap();
  commit(&fresh, &[PathBuf::from("a.txt")], "First", "").unwrap();
  assert_eq!(summary(&fresh).unwrap().changed(), 0);
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(fresh).unwrap();
}

#[test]
fn changing_the_remote_address_keeps_the_remote_and_adds_origin_when_missing() {
  use ws_git::{remote_url, set_remote_url};
  let dir = temp_dir("set-remote");
  assert!(set_remote_url(&dir, "https://github.com/a/b.git").is_err());
  git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  assert_eq!(remote_url(&dir), None);
  set_remote_url(&dir, "https://github.com/cagatayldzz/relvo.git").unwrap();
  assert_eq!(remote_url(&dir).as_deref(), Some("https://github.com/cagatayldzz/relvo.git"));
  set_remote_url(&dir, " https://github.com/cagatayldzz/appforge.git ").unwrap();
  assert_eq!(remote_url(&dir).as_deref(), Some("https://github.com/cagatayldzz/appforge.git"));
  assert_eq!(git2::Repository::open(&dir).unwrap().remotes().unwrap().len(), 1);
  assert!(set_remote_url(&dir, "  ").is_err());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_staged_rename_is_one_change_at_the_new_path_and_its_diff_shows_only_the_edit() {
  use std::path::Path;
  use ws_git::{renamed_file_diff, ChangeKind};

  let dir = temp_dir("rename");
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let body: String = (0..30).map(|line| format!("line {line}\n")).collect();
  fs::write(dir.join("old.txt"), &body).unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(Path::new("old.txt")).unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  repository.commit(Some("HEAD"), &signature, &signature, "first", &tree, &[]).unwrap();

  fs::rename(dir.join("old.txt"), dir.join("new.txt")).unwrap();
  fs::write(dir.join("new.txt"), body.replace("line 3\n", "line three\n")).unwrap();
  index.remove_path(Path::new("old.txt")).unwrap();
  index.add_path(Path::new("new.txt")).unwrap();
  index.write().unwrap();

  let found = summary(&dir).unwrap();
  assert_eq!(found.changes.len(), 1, "{:?}", found.changes);
  let change = &found.changes[0];
  assert_eq!((change.path.as_path(), change.kind, change.from.as_deref()), (Path::new("new.txt"), ChangeKind::Renamed, Some(Path::new("old.txt"))));
  let patch = renamed_file_diff(&dir, Path::new("new.txt"), Path::new("old.txt")).unwrap();
  assert!(patch.contains("+line three") && patch.contains("-line 3"), "{patch}");
  assert!(!patch.contains("-line 4"), "{patch}");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_conflicted_file_shows_its_conflict_markers_in_the_diff() {
  use std::path::Path;
  use ws_git::{file_diff, ChangeKind};

  let dir = temp_dir("conflict");
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let commit = |message: &str, parents: &[&git2::Commit]| {
    let mut index = repository.index().unwrap();
    index.add_path(Path::new("f.txt")).unwrap();
    let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
    repository.commit(Some("HEAD"), &signature, &signature, message, &tree, parents).unwrap()
  };
  fs::write(dir.join("f.txt"), "one\ntwo\nthree\n").unwrap();
  let base = repository.find_commit(commit("base", &[])).unwrap();
  repository.branch("other", &base, false).unwrap();
  fs::write(dir.join("f.txt"), "one\nmain change\nthree\n").unwrap();
  commit("on main", &[&base]);
  repository.set_head("refs/heads/other").unwrap();
  repository.checkout_head(Some(git2::build::CheckoutBuilder::new().force())).unwrap();
  fs::write(dir.join("f.txt"), "one\nother change\nthree\n").unwrap();
  let other = repository.find_commit(commit("on other", &[&base])).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  repository.checkout_head(Some(git2::build::CheckoutBuilder::new().force())).unwrap();
  let annotated = repository.find_annotated_commit(other.id()).unwrap();
  repository.merge(&[&annotated], None, None).unwrap();

  let found = summary(&dir).unwrap();
  assert_eq!(found.changes.len(), 1);
  assert_eq!(found.changes[0].kind, ChangeKind::Conflicted);
  let patch = file_diff(&dir, Path::new("f.txt")).unwrap();
  assert!(patch.contains("+<<<<<<<") && patch.contains("+>>>>>>>"), "{patch}");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn many_files_are_discarded_in_one_go_and_a_failure_names_only_its_own_file() {
  use ws_git::discard_many;
  let dir = committed_repository("discard-many");
  fs::write(dir.join("kept.txt"), "edited").unwrap();
  fs::remove_file(dir.join("other.txt")).unwrap();
  let mut files = vec![PathBuf::from("kept.txt"), PathBuf::from("other.txt")];
  for index in 0..300 {
    let name = format!("fresh-{index}.txt");
    fs::write(dir.join(&name), "new").unwrap();
    files.push(PathBuf::from(name));
  }
  assert_eq!(summary(&dir).unwrap().changed(), 302);
  let failed = discard_many(&dir, &files).unwrap();
  assert!(failed.is_empty(), "{failed:?}");
  assert_eq!(fs::read_to_string(dir.join("kept.txt")).unwrap(), "original");
  assert_eq!(fs::read_to_string(dir.join("other.txt")).unwrap(), "other");
  assert!(!dir.join("fresh-0.txt").exists() && !dir.join("fresh-299.txt").exists());
  assert_eq!(summary(&dir).unwrap().changed(), 0);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discarding_new_files_removes_the_folders_they_leave_empty_and_only_those() {
  use ws_git::discard_many;
  let dir = committed_repository("discard-folders");
  fs::create_dir_all(dir.join("gen/inner/deep")).unwrap();
  fs::write(dir.join("gen/inner/deep/a.bin"), "a").unwrap();
  fs::write(dir.join("gen/inner/b.bin"), "b").unwrap();
  fs::create_dir_all(dir.join("shared")).unwrap();
  fs::write(dir.join("shared/discarded.bin"), "x").unwrap();
  fs::write(dir.join("shared/kept.bin"), "y").unwrap();
  let files: Vec<PathBuf> = ["gen/inner/deep/a.bin", "gen/inner/b.bin", "shared/discarded.bin"].iter().map(PathBuf::from).collect();
  assert!(discard_many(&dir, &files).unwrap().is_empty());
  assert!(!dir.join("gen").exists(), "the folders that only held discarded files are gone");
  assert!(dir.join("shared/kept.bin").exists(), "a folder with something else in it stays");
  assert!(dir.join("kept.txt").exists());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn thousands_of_ignore_rules_are_written_at_once() {
  let dir = committed_repository("ignore-many");
  let rules: Vec<String> = (0..30_000).map(|index| format!("/cache/file-{}.bin", index % 20_000)).collect();
  let started = std::time::Instant::now();
  ws_git::add_to_gitignore(&dir, &rules).unwrap();
  assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
  let text = fs::read_to_string(dir.join(".gitignore")).unwrap();
  assert_eq!(text.lines().count(), 20_000, "a rule given twice is written once");
  fs::remove_dir_all(dir).unwrap();
}
