//! Where the pushed default branch stands is read from what the repository knows of `origin`.

use git2::{Repository, Signature};

#[test]
fn the_default_branch_of_origin_is_found_with_and_without_its_head() {
  let folder = tempfile::tempdir().unwrap();
  let repository = Repository::init(folder.path()).unwrap();
  assert_eq!(ws_git::remote_default_tip(folder.path()), None);
  let author = Signature::now("Test", "test@example.com").unwrap();
  let tree = repository.find_tree(repository.index().unwrap().write_tree().unwrap()).unwrap();
  let commit = repository.commit(Some("HEAD"), &author, &author, "start", &tree, &[]).unwrap();
  repository.reference("refs/remotes/origin/main", commit, true, "test").unwrap();
  assert_eq!(ws_git::remote_default_tip(folder.path()), Some(("main".into(), commit.to_string())));
  repository.reference("refs/remotes/origin/trunk", commit, true, "test").unwrap();
  repository.reference_symbolic("refs/remotes/origin/HEAD", "refs/remotes/origin/trunk", true, "test").unwrap();
  assert_eq!(ws_git::remote_default_tip(folder.path()).map(|(name, _)| name), Some("trunk".into()));
}
