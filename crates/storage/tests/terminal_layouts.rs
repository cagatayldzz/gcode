//! Checks that terminal layouts survive a save, stay within bounds and ignore damaged entries.

use std::path::{Path, PathBuf};
use ws_storage::{LayoutCut, SavedLayout, SavedNode, TerminalLayouts, MAX_LAYOUT_DEPTH, MAX_PANES, MAX_TABS};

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

/// A complete tree of splits `depth` levels deep, every pane in its own folder.
fn tree(depth: usize, prefix: &str) -> SavedNode {
  if depth == 0 {
    return pane(prefix);
  }
  SavedNode::Split {
    columns: depth.is_multiple_of(2),
    first: Box::new(tree(depth - 1, &format!("{prefix}a"))),
    second: Box::new(tree(depth - 1, &format!("{prefix}b"))),
  }
}

#[test]
fn layouts_are_cut_to_their_bounds() {
  let mut layouts = TerminalLayouts::default();
  let many = SavedLayout { tabs: (0..MAX_TABS + 5).map(|index| pane(&format!("/p/{index}"))).collect(), active: 99 };
  let cut = layouts.set(Path::new("/p"), many);
  let kept = &layouts.projects[Path::new("/p")];
  assert_eq!((kept.tabs.len(), kept.active), (MAX_TABS, MAX_TABS - 1));
  assert_eq!(cut, LayoutCut { merged_panes: 0, dropped_tabs: 5 });
  // A tab that no longer fits in the pane budget is dropped; a later tab that does fit is kept.
  let full = tree(MAX_LAYOUT_DEPTH, "/f");
  assert_eq!(full.panes(), 1 << MAX_LAYOUT_DEPTH);
  let cut = layouts.set(Path::new("/q"), SavedLayout { tabs: vec![full.clone(), full.clone(), pane("/last")], active: 0 });
  let tabs = &layouts.projects[Path::new("/q")].tabs;
  assert_eq!((tabs.len(), tabs[1].clone()), (2, pane("/last")));
  assert_eq!(cut, LayoutCut { merged_panes: 0, dropped_tabs: 1 });
  // One full tab always fits in the pane budget, or this test would prove nothing.
  const { assert!(MAX_PANES >= 1 << MAX_LAYOUT_DEPTH) };
}

#[test]
fn the_shown_tab_stays_the_shown_tab_when_earlier_tabs_are_dropped() {
  let mut layouts = TerminalLayouts::default();
  let full = tree(MAX_LAYOUT_DEPTH, "/f");
  // The second tab does not fit; the third, which was shown, moves up one place.
  layouts.set(Path::new("/p"), SavedLayout { tabs: vec![full.clone(), full, pane("/shown")], active: 2 });
  let layout = &layouts.projects[Path::new("/p")];
  assert_eq!((layout.tabs.len(), layout.active, layout.tabs[layout.active].clone()), (2, 1, pane("/shown")));
}

#[test]
fn splits_nested_too_deep_are_merged_and_the_tab_survives() {
  let mut layouts = TerminalLayouts::default();
  // A tab one level beyond the bound, with a pane beside it that must not be lost.
  let deep = SavedNode::Split { columns: true, first: Box::new(tree(MAX_LAYOUT_DEPTH + 1, "/d")), second: Box::new(pane("/sibling")) };
  let cut = layouts.set(Path::new("/p"), SavedLayout { tabs: vec![pane("/one"), deep], active: 1 });
  let layout = &layouts.projects[Path::new("/p")];
  assert_eq!((layout.tabs.len(), layout.active), (2, 1));
  // The deep subtree starts one level down, so its nodes at the bound are 8 subtrees of 4 panes, each merged into one pane.
  assert_eq!(cut.merged_panes, 8 * 3);
  assert_eq!(cut.dropped_tabs, 0);
  assert_eq!(layout.tabs[1].panes(), 8 + 1);
  // The innermost split of every branch keeps its first folder, and the sibling keeps its own.
  fn folders(node: &SavedNode, out: &mut Vec<PathBuf>) {
    match node {
      SavedNode::Pane { directory } => out.push(directory.clone()),
      SavedNode::Split { first, second, .. } => {
        folders(first, out);
        folders(second, out);
      }
    }
  }
  let mut found = Vec::new();
  folders(&layout.tabs[1], &mut found);
  assert!(found.contains(&PathBuf::from("/sibling")) && found.contains(&PathBuf::from("/daaaaa")), "{found:?}");
}

#[test]
fn a_layout_at_the_depth_bound_is_kept_as_it_is() {
  let mut layouts = TerminalLayouts::default();
  let at_bound = tree(MAX_LAYOUT_DEPTH, "/b");
  let cut = layouts.set(Path::new("/p"), SavedLayout { tabs: vec![at_bound.clone()], active: 0 });
  assert!(cut.is_empty());
  assert_eq!(layouts.projects[Path::new("/p")].tabs, vec![at_bound]);
}

#[test]
fn damaged_entries_are_ignored_and_deep_ones_are_merged_on_load() {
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
  assert_eq!(loaded.projects.len(), 2, "the project with only a damaged tab and the empty one are left out");
  assert_eq!(loaded.projects[Path::new("/ok")].tabs, vec![pane("/ok")]);
  // The deep tab is not lost: its splits beyond the bound are merged, and its outer panes stay.
  let tab = &loaded.projects[Path::new("/deep")].tabs[0];
  assert!(tab.panes() > 1 && tab.panes() <= 1 << MAX_LAYOUT_DEPTH, "{}", tab.panes());
}
