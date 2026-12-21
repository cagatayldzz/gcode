//! Which projects the navigator keeps.

use ws_storage::ProjectList;

/// Adding and opening list a project, and the mark is saved.
#[test]
fn an_added_project_stays_listed() {
  let directory = tempfile::tempdir().unwrap();
  let file = directory.path().join("projects.json");
  let mut projects = ProjectList::default();
  projects.add(directory.path().join("first"));
  projects.add_all([directory.path().join("second")]);
  projects.add(directory.path().join("third"));
  assert!(projects.projects.iter().all(|project| project.listed));
  projects.save(&file).unwrap();
  assert_eq!(ProjectList::load(&file), projects);
  // What the project's dialog keeps is saved with it.
  let kept = &mut projects.projects[1];
  (kept.pinned, kept.worktree_setup, kept.worktree_teardown) = (true, "make deps".into(), "make stop".into());
  kept.disabled_assistants = vec!["other".into()];
  projects.save(&file).unwrap();
  assert_eq!(ProjectList::load(&file), projects);
  // A project from before the mark existed is listed when it is opened.
  projects.projects[0].listed = false;
  projects.active = Some(directory.path().join("first"));
  assert!(projects.list_active());
  assert!(!projects.list_active());
}
