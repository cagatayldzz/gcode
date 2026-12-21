//! Checks conflict marker parsing on complete blocks and incomplete text.

use ws_git::conflict_markers::conflict_regions;

#[test]
fn finds_every_closed_conflict_block_with_its_sides() {
  let text = "a\n<<<<<<< test\nours 1\nours 2\n=======\ntheirs\n>>>>>>> develop\nb\n<<<<<<< test\nx\n=======\ny\n>>>>>>> develop\n";
  let regions = conflict_regions(text);
  assert_eq!(regions.len(), 2);
  assert_eq!((regions[0].lines.clone(), regions[0].ours.clone(), regions[0].theirs.clone()), (1..7, 2..4, 5..6));
  assert_eq!(regions[1].lines, 8..13);
}

#[test]
fn skips_unclosed_blocks_and_ignores_plain_text() {
  assert!(conflict_regions("<<<<<<< test\nours\n=======\ntheirs\n").is_empty());
  assert!(conflict_regions("a\n==========\nb\n").is_empty());
  assert!(conflict_regions("").is_empty());
}

#[test]
fn an_ancestor_section_belongs_to_neither_side() {
  // `diff3` and `zdiff3` both write the same marker layout.
  let text = "a\n<<<<<<< ours\nmine 1\nmine 2\n||||||| base\noriginal\n=======\ntheirs\n>>>>>>> develop\nb\n";
  let regions = conflict_regions(text);
  assert_eq!(regions.len(), 1);
  let lines: Vec<&str> = text.lines().collect();
  let region = &regions[0];
  assert_eq!(region.lines, 1..9);
  assert_eq!(&lines[region.ours.clone()], ["mine 1", "mine 2"]);
  assert_eq!(&lines[region.ancestor.clone().unwrap()], ["original"]);
  assert_eq!(&lines[region.theirs.clone()], ["theirs"]);
}

#[test]
fn a_block_without_an_ancestor_has_none_and_an_empty_ancestor_is_kept() {
  assert_eq!(conflict_regions("<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n")[0].ancestor, None);
  let empty = conflict_regions("<<<<<<< a\nx\n|||||||\n=======\ny\n>>>>>>> b\n");
  assert_eq!((empty[0].ours.clone(), empty[0].ancestor.clone(), empty[0].theirs.clone()), (1..2, Some(3..3), 4..5));
}

#[test]
fn misplaced_ancestor_markers_make_a_block_invalid() {
  // After the separator, twice, outside any block and in an unclosed block.
  assert!(conflict_regions("<<<<<<< a\nx\n=======\ny\n|||||||\n>>>>>>> b\n").is_empty());
  assert!(conflict_regions("<<<<<<< a\n|||||||\nz\n|||||||\n=======\ny\n>>>>>>> b\n").is_empty());
  assert!(conflict_regions("|||||||\nx\n=======\ny\n>>>>>>> b\n").is_empty());
  assert!(conflict_regions("<<<<<<< a\n|||||||\nz\n=======\ny\n").is_empty());
}

#[test]
fn a_real_diff3_merge_keeps_the_base_text_out_of_ours() {
  use std::path::Path;

  let dir = tempfile::tempdir().unwrap();
  let repository = git2::Repository::init_opts(dir.path(), git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let commit = |message: &str, parents: &[&git2::Commit]| {
    let mut index = repository.index().unwrap();
    index.add_path(Path::new("f.txt")).unwrap();
    let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
    repository.commit(Some("HEAD"), &signature, &signature, message, &tree, parents).unwrap()
  };
  let write = |text: &str| std::fs::write(dir.path().join("f.txt"), text).unwrap();
  let force = || repository.checkout_head(Some(git2::build::CheckoutBuilder::new().force())).unwrap();
  write("one\nbase line\nthree\n");
  let base = repository.find_commit(commit("base", &[])).unwrap();
  repository.branch("other", &base, false).unwrap();
  write("one\nmain change\nthree\n");
  commit("on main", &[&base]);
  repository.set_head("refs/heads/other").unwrap();
  force();
  write("one\nother change\nthree\n");
  let other = repository.find_commit(commit("on other", &[&base])).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  force();
  // The merge writes its markers with the three-section style.
  let annotated = repository.find_annotated_commit(other.id()).unwrap();
  let mut checkout = git2::build::CheckoutBuilder::new();
  checkout.conflict_style_diff3(true);
  repository.merge(&[&annotated], None, Some(&mut checkout)).unwrap();

  let text = std::fs::read_to_string(dir.path().join("f.txt")).unwrap();
  assert!(text.contains("|||||||"), "{text}");
  let regions = conflict_regions(&text);
  assert_eq!(regions.len(), 1, "{text}");
  let lines: Vec<&str> = text.lines().collect();
  assert_eq!(&lines[regions[0].ours.clone()], ["main change"]);
  assert_eq!(&lines[regions[0].ancestor.clone().unwrap()], ["base line"]);
  assert_eq!(&lines[regions[0].theirs.clone()], ["other change"]);
}
