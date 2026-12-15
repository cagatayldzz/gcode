//! Checks that terminal layouts survive a save, stay within bounds and ignore damaged entries.

use std::path::{Path, PathBuf};
use ws_storage::{SavedLayout, SavedNode, TerminalLayouts, MAX_PANES, MAX_TABS};

fn pane(directory: &str) -> SavedNode {
  SavedNode::Pane { directory: PathBuf::from(directory) }
}

#[test]
fn a_layout_with_splits_survives_a_save_and_load() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("terminal_layouts.json");
  let split = SavedNode::Split {
    columns: true,
    first: Box::new(pane("/work/app")),
    second: Box::new(SavedNode::Split { columns: false, first: Box::new(pane("/work/app/web")), second: Box::new(pane("/work/app/api")) }),
  };
  let layout = SavedLayout { tabs: vec![pane("/work/app"), split], active: 1 };
  let mut layouts = TerminalLayouts::default();
  layouts.set(Path::new("/work/app"), layout.clone());
  layouts.save(&path).unwrap();
  assert_eq!(TerminalLayouts::load(&path).projects[Path::new("/work/app")], layout);
  // An empty layout forgets the project.
  layouts.set(Path::new("/work/app"), SavedLayout::default());
  assert!(layouts.projects.is_empty());
}

#[test]
fn layouts_are_cut_to_their_bounds() {
  let mut layouts = TerminalLayouts::default();
  let many = SavedLayout { tabs: (0..MAX_TABS + 5).map(|index| pane(&format!("/p/{index}"))).collect(), active: 99 };
  layouts.set(Path::new("/p"), many);
  let kept = &layouts.projects[Path::new("/p")];
  assert_eq!((kept.tabs.len(), kept.active), (MAX_TABS, MAX_TABS - 1));
  // A tab that would push the project over its pane limit is dropped with the ones after it.
  let wide =
    |count: usize| (1..count).fold(pane("/p"), |node, _| SavedNode::Split { columns: true, first: Box::new(node), second: Box::new(pane("/p")) });
  layouts.set(Path::new("/q"), SavedLayout { tabs: vec![wide(MAX_PANES), wide(2)], active: 0 });
  assert_eq!(layouts.projects[Path::new("/q")].tabs.len(), 1);
}

#[test]
fn damaged_or_too_deep_entries_are_ignored() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("terminal_layouts.json");
  let deep =
    (0..8).fold(r#"{"directory":"/x"}"#.to_string(), |inner, _| format!(r#"{{"columns":true,"first":{inner},"second":{{"directory":"/y"}}}}"#));
  std::fs::write(
    &path,
    format!(r#"{{"schema_version":1,"projects":{{"/ok":{{"active":0,"tabs":[{{"directory":"/ok"}},{{"columns":"yes"}}]}},"/deep":{{"tabs":[{deep}]}},"/empty":{{"tabs":[]}}}}}}"#),
  )
  .unwrap();
  let loaded = TerminalLayouts::load(&path);
  assert_eq!(loaded.projects.len(), 1);
  assert_eq!(loaded.projects[Path::new("/ok")].tabs, vec![pane("/ok")]);
}
