//! Checks searching history by message and by changed text in a temporary repository.

mod common;

use std::{fs, path::Path};
use ws_git::{search_commits, SearchKind};

fn commit(dir: &Path, file: &str, text: &str, message: &str, seconds: i64) {
  fs::write(dir.join(file), text).unwrap();
  let repository = git2::Repository::open(dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::new("Ada", "ada@example.com", &git2::Time::new(seconds, 0)).unwrap();
  let parent = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  repository.commit(Some("HEAD"), &signature, &signature, message, &tree, &parent.iter().collect::<Vec<_>>()).unwrap();
}

#[test]
fn messages_and_changed_text_are_found_literally() {
  let directory = tempfile::tempdir().unwrap();
  git2::Repository::init_opts(directory.path(), git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  commit(directory.path(), "a.txt", "alpha\n", "Add the Parser", 1_000);
  commit(directory.path(), "a.txt", "alpha\nneedle_value()\n", "Wire it up", 2_000);
  commit(directory.path(), "a.txt", "alpha\n", "Remove the call", 3_000);

  let by_message = search_commits(directory.path(), "parser", SearchKind::Message).unwrap();
  assert_eq!(by_message.len(), 1);
  assert_eq!((by_message[0].summary.as_str(), by_message[0].author.as_str(), by_message[0].time), ("Add the Parser", "Ada", 1_000));

  // The pickaxe finds the commit that added the text and the one that removed it, newest first.
  let by_content = search_commits(directory.path(), "needle_value()", SearchKind::Content).unwrap();
  assert_eq!(by_content.iter().map(|found| found.summary.as_str()).collect::<Vec<_>>(), ["Remove the call", "Wire it up"]);

  // A pattern character is text, and an option-like query is not an option.
  assert!(search_commits(directory.path(), ".*", SearchKind::Message).unwrap().is_empty());
  assert!(search_commits(directory.path(), "--all", SearchKind::Message).unwrap().is_empty());
  assert!(search_commits(directory.path(), "  ", SearchKind::Message).is_err());
}

#[test]
fn a_cancelled_search_reports_it_instead_of_results() {
  let dir = tempfile::tempdir().unwrap();
  git2::Repository::init(dir.path()).unwrap();
  common::trust(dir.path());
  let token = ws_git::CancelToken::default();
  token.cancel();
  let found = ws_git::with_cancel(&token, || ws_git::search_commits(dir.path(), "anything", ws_git::SearchKind::Message));
  assert_eq!(found.unwrap_err(), ws_git::CANCELLED);
  assert_eq!(ws_git::with_cancel(&token, || ws_git::update_submodules(dir.path())).unwrap_err(), ws_git::CANCELLED);
}
