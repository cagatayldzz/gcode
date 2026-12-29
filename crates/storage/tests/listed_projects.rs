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
  kept.pinned = true;
  kept.disabled_assistants = vec!["other".into()];
  projects.save(&file).unwrap();
  assert_eq!(ProjectList::load(&file), projects);
  // A project from before the mark existed is listed when it is opened.
  projects.projects[0].listed = false;
  projects.active = Some(directory.path().join("first"));
  assert!(projects.list_active());
  assert!(!projects.list_active());
}

/// Categories are added, renamed, ordered and deleted, and deleting one keeps its projects.
#[test]
fn categories_are_managed() {
  let directory = tempfile::tempdir().unwrap();
  let mut projects = ProjectList::default();
  projects.add(directory.path().join("first"));
  let work = projects.add_category("Work").unwrap();
  assert_eq!(projects.add_category(" Work "), Some(work.clone()));
  assert_eq!(projects.add_category("  "), None);
  let play = projects.add_category("Play").unwrap();
  assert_ne!(work, play);
  projects.projects[0].category = Some(work.clone());
  projects.move_category(&play, true);
  projects.move_category(&play, true);
  projects.rename_category(&work, "Office");
  projects.toggle_category(&work);
  projects.toggle_others();
  let file = directory.path().join("projects.json");
  projects.save(&file).unwrap();
  let loaded = ProjectList::load(&file);
  assert_eq!(loaded, projects);
  assert_eq!(loaded.categories.iter().map(|category| category.name.as_str()).collect::<Vec<_>>(), ["Play", "Office"]);
  projects.remove_category(&work);
  assert_eq!(projects.categories.len(), 1);
  assert_eq!(projects.projects[0].category, None);
}
