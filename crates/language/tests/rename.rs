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
