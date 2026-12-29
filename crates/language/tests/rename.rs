//! Checks reading and previewing workspace edits: both shapes, several files, Unicode positions, and refusals.

use serde_json::json;
use std::{collections::HashMap, path::Path};
use ws_language::{file_uri, parse_workspace_edit, preview, stale_file};

fn edit(line: u32, from: u32, to: u32, text: &str) -> serde_json::Value {
  json!({ "range": { "start": { "line": line, "character": from }, "end": { "line": line, "character": to } }, "newText": text })
}

#[test]
fn a_rename_across_files_is_read_in_both_shapes_and_previewed_with_utf16_columns() {
  let root = Path::new("/project");
  let (a, b) = (root.join("a.ts"), root.join("b.ts"));
  let by_changes = json!({ "changes": { file_uri(&a): [edit(0, 6, 9, "renamed")], file_uri(&b): [edit(1, 4, 7, "renamed")] } });
  let by_document_changes = json!({ "documentChanges": [
    { "textDocument": { "uri": file_uri(&a), "version": 1 }, "edits": [edit(0, 6, 9, "renamed")] },
    { "textDocument": { "uri": file_uri(&b), "version": null }, "edits": [edit(1, 4, 7, "renamed")] },
  ] });
  // "foo" on line 1 of b.ts starts after the crab (2 UTF-16 units) and a space: column 3.
  let texts = HashMap::from([(a.clone(), "const foo = 1;\n".to_string()), (b.clone(), "x\n🦀 foo()\n".to_string())]);
  for value in [&by_changes, &by_document_changes] {
    let files = parse_workspace_edit(value, root).unwrap();
    assert_eq!(files.len(), 2);
  }
  // The crab is two UTF-16 units, so the shifted column is what the server would send.
  let shifted = json!({ "changes": { file_uri(&b): [edit(1, 3, 6, "renamed")] } });
  let files = parse_workspace_edit(&shifted, root).unwrap();
  let previews = preview(&files, |path| texts.get(path).cloned()).unwrap();
  assert_eq!(previews[0].after, "x\n🦀 renamed()\n");
  assert_eq!(previews[0].count, 1);
}

#[test]
fn file_operations_and_files_outside_the_project_refuse_the_whole_edit() {
  let root = Path::new("/project");
  let create = json!({ "documentChanges": [{ "kind": "create", "uri": file_uri(&root.join("new.ts")) }] });
  assert!(parse_workspace_edit(&create, root).unwrap_err().contains("create, rename or delete"));
  let outside = json!({ "changes": { file_uri(Path::new("/etc/hosts")): [edit(0, 0, 1, "x")] } });
  assert!(parse_workspace_edit(&outside, root).unwrap_err().contains("outside the project"));
  let not_a_file = json!({ "changes": { "https://example.com/a.ts": [edit(0, 0, 1, "x")] } });
  assert!(parse_workspace_edit(&not_a_file, root).is_err());
}

#[test]
fn an_edit_that_does_not_fit_the_text_fails_the_preview_and_nothing_is_invented() {
  let root = Path::new("/project");
  let a = root.join("a.ts");
  let files = parse_workspace_edit(&json!({ "changes": { file_uri(&a): [edit(5, 0, 1, "x")] } }), root).unwrap();
  assert!(preview(&files, |_| Some("one line\n".into())).is_err());
  assert!(preview(&files, |_| None).unwrap_err().contains("Could not read"));
  assert!(parse_workspace_edit(&json!({}), root).unwrap().is_empty());
}

#[test]
fn a_preview_made_from_old_text_is_stale_when_any_of_its_files_changed_or_vanished() {
  let root = Path::new("/project");
  let (a, b) = (root.join("a.ts"), root.join("b.ts"));
  let value = json!({ "changes": { file_uri(&a): [edit(0, 0, 3, "new")], file_uri(&b): [edit(0, 0, 3, "new")] } });
  let files = parse_workspace_edit(&value, root).unwrap();
  let texts = HashMap::from([(a.clone(), "old a\n".to_string()), (b.clone(), "old b\n".to_string())]);
  let previews = preview(&files, |path| texts.get(path).cloned()).unwrap();

  assert_eq!(stale_file(&previews, |path| texts.get(path).cloned()), None);
  assert_eq!(stale_file(&previews, |path| if path == b { Some("edited b\n".into()) } else { texts.get(path).cloned() }), Some(b.as_path()));
  assert_eq!(stale_file(&previews, |path| (path != a).then(|| "old b\n".into())), Some(a.as_path()));
}

/// A disk in a map that fails the operations it is told to, to see what a rename leaves behind.
struct FaultyDisk {
  files: std::sync::Mutex<HashMap<std::path::PathBuf, String>>,
  /// Staged files by their name, waiting to replace a target.
  staged: std::sync::Mutex<HashMap<std::path::PathBuf, String>>,
  /// Targets whose staging fails.
  fail_stage: Vec<std::path::PathBuf>,
  /// Targets whose replacement fails, and how many replacements of it fail before it works again (`usize::MAX` for always).
  fail_replace: std::sync::Mutex<HashMap<std::path::PathBuf, usize>>,
  counter: std::sync::atomic::AtomicUsize,
}

impl FaultyDisk {
  fn new(files: &[(&std::path::Path, &str)]) -> Self {
    Self {
      files: std::sync::Mutex::new(files.iter().map(|(path, text)| (path.to_path_buf(), text.to_string())).collect()),
      staged: Default::default(),
      fail_stage: Vec::new(),
      fail_replace: Default::default(),
      counter: Default::default(),
    }
  }

  /// The text of a file now.
  fn text(&self, path: &std::path::Path) -> String {
    self.files.lock().unwrap()[path].clone()
  }
}

impl ws_language::Disk for FaultyDisk {
  fn stage(&self, target: &std::path::Path, text: &str) -> std::io::Result<std::path::PathBuf> {
    if self.fail_stage.iter().any(|path| path == target) {
      return Err(std::io::Error::other("disk full"));
    }
    let id = self.counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let staged = std::path::PathBuf::from(format!("/staged/{id}"));
    self.staged.lock().unwrap().insert(staged.clone(), text.to_string());
    Ok(staged)
  }

  fn replace(&self, staged: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
    let mut failing = self.fail_replace.lock().unwrap();
    if let Some(left) = failing.get_mut(target).filter(|left| **left > 0) {
      *left = left.saturating_sub(1);
      return Err(std::io::Error::other("permission denied"));
    }
    let text = self.staged.lock().unwrap().remove(staged).unwrap();
    self.files.lock().unwrap().insert(target.to_path_buf(), text);
    Ok(())
  }

  fn discard(&self, staged: &std::path::Path) {
    self.staged.lock().unwrap().remove(staged);
  }
}

/// Three previews of files in `/project`, each renaming `old` to `new`.
fn three_previews() -> (Vec<ws_language::Preview>, [std::path::PathBuf; 3]) {
  let paths = ["a.ts", "b.ts", "c.ts"].map(|name| Path::new("/project").join(name));
  let previews =
    paths.iter().map(|path| ws_language::Preview { path: path.clone(), before: "old\n".into(), after: "new\n".into(), count: 1 }).collect();
  (previews, paths)
}

#[test]
fn every_file_is_written_when_nothing_fails() {
  let (previews, paths) = three_previews();
  let disk = FaultyDisk::new(&[(&paths[0], "old\n"), (&paths[1], "old\n"), (&paths[2], "old\n")]);
  ws_language::write_files(&previews.iter().collect::<Vec<_>>(), &disk).unwrap();
  assert!(paths.iter().all(|path| disk.text(path) == "new\n"));
  assert!(disk.staged.lock().unwrap().is_empty(), "no staged file is left behind");
  // Nothing to write is nothing to do.
  ws_language::write_files(&[], &disk).unwrap();
}

#[test]
fn a_file_that_cannot_be_staged_changes_nothing_at_all() {
  let (previews, paths) = three_previews();
  let mut disk = FaultyDisk::new(&[(&paths[0], "old\n"), (&paths[1], "old\n"), (&paths[2], "old\n")]);
  // The last file fails, after two were staged successfully.
  disk.fail_stage = vec![paths[2].clone()];
  let error = ws_language::write_files(&previews.iter().collect::<Vec<_>>(), &disk).unwrap_err();
  assert!(error.contains("c.ts") && error.contains("disk full") && error.contains("No file was changed"), "{error}");
  assert!(paths.iter().all(|path| disk.text(path) == "old\n"));
  assert!(disk.staged.lock().unwrap().is_empty(), "the staged files were removed");
}

#[test]
fn a_failure_while_replacing_restores_the_files_already_written() {
  let (previews, paths) = three_previews();
  let disk = FaultyDisk::new(&[(&paths[0], "old\n"), (&paths[1], "old\n"), (&paths[2], "old\n")]);
  // The last file cannot be replaced, after the first two were.
  disk.fail_replace.lock().unwrap().insert(paths[2].clone(), usize::MAX);
  let error = ws_language::write_files(&previews.iter().collect::<Vec<_>>(), &disk).unwrap_err();
  assert!(error.contains("c.ts") && error.contains("permission denied") && error.contains("restored"), "{error}");
  assert!(paths.iter().all(|path| disk.text(path) == "old\n"), "every file has its original text again");
  assert!(disk.staged.lock().unwrap().is_empty());
}

#[test]
fn a_file_that_cannot_be_restored_is_named_in_the_error() {
  let (previews, paths) = three_previews();
  let disk = FaultyDisk::new(&[(&paths[0], "old\n"), (&paths[1], "old\n"), (&paths[2], "old\n")]);
  // `b.ts` is written, then `c.ts` fails; putting `b.ts` back fails too, but `a.ts` is restored.
  disk.fail_replace.lock().unwrap().insert(paths[2].clone(), usize::MAX);
  struct Wrapper<'a>(&'a FaultyDisk, std::sync::atomic::AtomicUsize);
  impl ws_language::Disk for Wrapper<'_> {
    fn stage(&self, target: &std::path::Path, text: &str) -> std::io::Result<std::path::PathBuf> {
      self.0.stage(target, text)
    }
    fn replace(&self, staged: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
      // Once the third file has failed, the restore of `b.ts` fails.
      if target.ends_with("b.ts") && self.1.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        return Err(std::io::Error::other("busy"));
      }
      let result = self.0.replace(staged, target);
      if result.is_err() {
        self.1.store(1, std::sync::atomic::Ordering::SeqCst);
      }
      result
    }
    fn discard(&self, staged: &std::path::Path) {
      self.0.discard(staged)
    }
  }
  let wrapper = Wrapper(&disk, Default::default());
  let error = ws_language::write_files(&previews.iter().collect::<Vec<_>>(), &wrapper).unwrap_err();
  assert!(error.contains("could not be restored") && error.contains("b.ts") && !error.contains("a.ts,"), "{error}");
  assert_eq!(disk.text(&paths[0]), "old\n", "the first file was restored");
  assert_eq!(disk.text(&paths[1]), "new\n", "the file that could not be restored is the one the message names");
  assert_eq!(disk.text(&paths[2]), "old\n");
}

#[test]
fn the_real_disk_refuses_a_read_only_file_before_changing_any_other() {
  use ws_language::{Preview, StdDisk};

  let dir = tempfile::tempdir().unwrap();
  let (writable, locked, missing) = (dir.path().join("a.ts"), dir.path().join("b.ts"), dir.path().join("gone.ts"));
  std::fs::write(&writable, "old\n").unwrap();
  std::fs::write(&locked, "old\n").unwrap();
  let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
  permissions.set_readonly(true);
  std::fs::set_permissions(&locked, permissions).unwrap();
  let preview = |path: &std::path::Path| Preview { path: path.to_path_buf(), before: "old\n".into(), after: "new\n".into(), count: 1 };

  let error = ws_language::write_files(&[&preview(&writable), &preview(&locked)], &StdDisk).unwrap_err();
  assert!(error.contains("b.ts") && error.contains("read-only") && error.contains("No file was changed"), "{error}");
  assert_eq!(std::fs::read_to_string(&writable).unwrap(), "old\n");
  // A file that vanished is refused the same way, and no staged file stays in the folder.
  let error = ws_language::write_files(&[&preview(&writable), &preview(&missing)], &StdDisk).unwrap_err();
  assert!(error.contains("gone.ts"), "{error}");
  assert_eq!(std::fs::read_to_string(&writable).unwrap(), "old\n");
  let mut names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
  names.sort();
  assert_eq!(names, ["a.ts", "b.ts"]);

  // Without a fault the files are replaced, keep their permissions, and leave nothing behind.
  let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
  #[allow(clippy::permissions_set_readonly_false)]
  permissions.set_readonly(false);
  std::fs::set_permissions(&locked, permissions).unwrap();
  ws_language::write_files(&[&preview(&writable), &preview(&locked)], &StdDisk).unwrap();
  assert_eq!(std::fs::read_to_string(&writable).unwrap(), "new\n");
  assert_eq!(std::fs::read_to_string(&locked).unwrap(), "new\n");
  assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

/// Closed files are written only while all of them are unchanged, and can be given their earlier text back.
#[test]
fn closed_files_are_written_only_when_unchanged_and_can_be_restored() {
  use ws_language::{restore_written, write_unchanged, Preview};
  let folder = tempfile::tempdir().unwrap();
  let previews: Vec<Preview> = ["a.rs", "b.rs"]
    .iter()
    .map(|name| {
      let path = folder.path().join(name);
      std::fs::write(&path, "old\n").unwrap();
      Preview { path, before: "old\n".into(), after: "new\n".into(), count: 1 }
    })
    .collect();
  let read = |index: usize| std::fs::read_to_string(&previews[index].path).unwrap();

  // One file edited since the preview keeps both from being written.
  std::fs::write(&previews[1].path, "edited\n").unwrap();
  assert!(write_unchanged(&previews).is_err());
  assert_eq!((read(0), read(1)), ("old\n".into(), "edited\n".into()));

  std::fs::write(&previews[1].path, "old\n").unwrap();
  write_unchanged(&previews).unwrap();
  assert_eq!((read(0), read(1)), ("new\n".into(), "new\n".into()));
  restore_written(&previews).unwrap();
  assert_eq!((read(0), read(1)), ("old\n".into(), "old\n".into()));
}
