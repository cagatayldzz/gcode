//! Checks what is kept when the window moves between projects.

#[allow(dead_code)]
#[path = "../src/job_scope.rs"]
mod job_scope;
#[allow(dead_code)]
#[path = "../src/project_state.rs"]
mod project_state;

use job_scope::Draft;
use project_state::Retained;
use std::path::Path;

/// A draft with this summary.
fn draft(summary: &str) -> Draft {
  Draft { summary: summary.into(), description: String::new() }
}

#[test]
fn a_project_gets_back_its_view_and_draft_once() {
  let mut kept = Retained::default();
  let (first, second) = (Path::new("/first"), Path::new("/second"));
  kept.leave(first, 1, draft("one"));
  assert_eq!(kept.enter(second), (None, Draft::default()), "a project seen for the first time starts empty");
  kept.leave(second, 2, Draft::default());
  assert_eq!(kept.enter(first), (Some(1), draft("one")));
  assert_eq!(kept.enter(first), (None, Draft::default()), "what is on screen is not kept");
  assert_eq!(kept.view_mut(second), Some(&mut 2));
}

#[test]
fn changes_made_elsewhere_reach_the_kept_state() {
  let mut kept = Retained::default();
  let root = Path::new("/project");
  kept.leave(root, 1, draft("typed"));
  kept.views_mut().for_each(|view| *view += 1);
  kept.drafts().clear(root);
  assert_eq!(kept.enter(root), (Some(2), Draft::default()));
  kept.leave(root, 3, Draft::default());
  kept.forget(root);
  assert_eq!(kept.enter(root).0, None);
}
