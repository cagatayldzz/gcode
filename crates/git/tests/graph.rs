//! Checks the commit graph on merges, a detached HEAD and a large history, in temporary repositories.

use git2::{Oid, Repository, Signature, Time};
use ws_git::{graph, lay_out, lost_commits, Edge};

/// Make a commit with an empty tree on the given parents, optionally moving a reference to it.
fn commit(repository: &Repository, message: &str, time: i64, parents: &[Oid], reference: Option<&str>) -> Oid {
  let signature = Signature::new("Ada", "ada@example.com", &Time::new(time, 0)).unwrap();
  let tree = repository.find_tree(repository.treebuilder(None).unwrap().write().unwrap()).unwrap();
  let parents: Vec<_> = parents.iter().map(|id| repository.find_commit(*id).unwrap()).collect();
  let id = repository.commit(None, &signature, &signature, message, &tree, &parents.iter().collect::<Vec<_>>()).unwrap();
  if let Some(reference) = reference {
    repository.reference(reference, id, true, "test").unwrap();
  }
  id
}

/// A repository whose HEAD is `main`.
fn repository() -> (tempfile::TempDir, Repository) {
  let dir = tempfile::tempdir().unwrap();
  let repository = Repository::init_opts(dir.path(), git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  (dir, repository)
}

#[test]
fn a_merge_opens_a_second_lane_that_closes_at_the_fork() {
  let (dir, repository) = repository();
  let base = commit(&repository, "base", 1, &[], None);
  let side = commit(&repository, "side", 2, &[base], Some("refs/heads/topic"));
  let main = commit(&repository, "main", 3, &[base], None);
  commit(&repository, "merge", 4, &[main, side], Some("refs/heads/main"));
  let rows = graph(dir.path(), 100).unwrap();
  let summaries: Vec<_> = rows.iter().map(|row| row.info.summary.as_str()).collect();
  assert_eq!(summaries[0], "merge");
  assert_eq!(summaries[3], "base");
  assert_eq!(rows[0].refs, ["HEAD", "main"]);
  let merge = &rows[0];
  assert_eq!(merge.edges, [Edge { from: 0, to: 0, upper: false }, Edge { from: 0, to: 1, upper: false }]);
  let side = &rows[2];
  assert_eq!((side.info.summary.as_str(), side.lane), ("side", 1));
  assert!(side.edges.contains(&Edge { from: 1, to: 0, upper: false }), "the side line comes back to the fork: {:?}", side.edges);
  assert_eq!((rows[3].lane, rows[3].edges.as_slice()), (0, &[Edge { from: 0, to: 0, upper: true }][..]));
}

#[test]
fn a_detached_head_is_in_the_graph_and_its_lost_commits_can_be_previewed() {
  let (dir, repository) = repository();
  let base = commit(&repository, "base", 1, &[], Some("refs/heads/main"));
  let lost = commit(&repository, "only here", 2, &[base], None);
  repository.set_head_detached(lost).unwrap();
  let rows = graph(dir.path(), 100).unwrap();
  assert_eq!((rows[0].info.summary.as_str(), rows[0].refs.as_slice()), ("only here", &["HEAD".to_string()][..]));
  repository.set_head("refs/heads/main").unwrap();
  let found = lost_commits(dir.path(), &lost.to_string(), 10).unwrap();
  assert_eq!(found.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["only here"]);
  assert!(lost_commits(dir.path(), &base.to_string(), 10).unwrap().is_empty());
  assert!(lost_commits(dir.path(), "not-a-commit", 10).is_err());
}

#[test]
fn a_large_history_is_cut_at_the_limit_and_stays_in_one_lane() {
  let (dir, repository) = repository();
  let mut parent = commit(&repository, "0", 0, &[], None);
  for number in 1..3_000 {
    parent = commit(&repository, &number.to_string(), number, &[parent], None);
  }
  repository.reference("refs/heads/main", parent, true, "test").unwrap();
  let rows = graph(dir.path(), 1_000).unwrap();
  assert_eq!(rows.len(), 1_000);
  assert!(rows.iter().all(|row| row.lane == 0 && row.edges.len() <= 2));
  assert!(lay_out::<u8>(&[]).is_empty());
}
