//! Runs the Notes extension against a host that keeps one document, as the app does for a project.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use ws_extensions::{data_file, parse_manifest, read_data, write_data, Host, Node, Script};

/// A host with a project and its one saved document; nothing else is available to the script.
#[derive(Default)]
struct Saved(Mutex<Option<Value>>);

impl Host for Saved {
  fn repository(&self) -> Option<Value> {
    None
  }

  fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
    Err("No repository.".into())
  }

  fn load_data(&self) -> Result<Option<Value>, String> {
    Ok(self.0.lock().unwrap().clone())
  }

  fn save_data(&self, value: Value) -> Result<(), String> {
    *self.0.lock().unwrap() = Some(value);
    Ok(())
  }
}

/// The script of the Notes extension, loaded with its manifest.
fn notes(host: Arc<Saved>) -> Script {
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/notes");
  let manifest = parse_manifest(&std::fs::read_to_string(root.join("manifest.json")).unwrap()).unwrap();
  Script::load(&manifest, &std::fs::read_to_string(root.join("main.rhai")).unwrap(), host).unwrap()
}

/// An event of the given kind, with its control and value.
fn event(kind: &str, id: &str, value: &str) -> Value {
  json!({"kind": kind, "id": id, "value": value, "values": {}})
}

/// Feed a series of events to the script and return the last state.
fn run(script: &Script, mut state: Value, events: &[Value]) -> Value {
  for event in events {
    state = script.update(&state, event).unwrap().state;
  }
  state
}

/// The ids of the buttons and the titles of the items in a view's sidebar and page.
fn shown(script: &Script, state: &Value) -> (Vec<String>, Vec<String>, bool) {
  let view = script.view(state).unwrap();
  let (mut buttons, mut titles, mut fills) = (Vec::new(), Vec::new(), false);
  for root in [Some(&view.sidebar), view.page.as_ref()].into_iter().flatten() {
    root.walk(&mut |node| match node {
      Node::Button { id, .. } => buttons.push(id.clone()),
      Node::Item { title, .. } => titles.push(title.clone()),
      Node::Input { fill: true, .. } => fills = true,
      _ => {}
    });
  }
  (buttons, titles, fills)
}

#[test]
fn a_note_is_written_listed_saved_and_deleted() {
  let host = Arc::new(Saved::default());
  let script = notes(host.clone());
  let state = script.update(&script.init().unwrap(), &event("init", "", "")).unwrap().state;
  assert_eq!(shown(&script, &state).1, Vec::<String>::new(), "no notes yet");

  // A new note is chosen at once, and what is typed becomes its title and is saved.
  let state = run(&script, state, &[event("click", "new", ""), event("input", "body", "Release plan\nShip on Friday")]);
  let (buttons, titles, fills) = shown(&script, &state);
  assert_eq!(titles, ["Release plan"]);
  assert!(buttons.contains(&"delete".to_string()) && fills, "the page has a delete button and an editor that fills it");
  assert_eq!(host.0.lock().unwrap().as_ref().unwrap()["notes"][0]["text"], "Release plan\nShip on Friday");

  // The saved notes come back when the project is opened again.
  let again = script.update(&script.init().unwrap(), &event("init", "", "")).unwrap().state;
  assert_eq!(shown(&script, &again).1, ["Release plan"]);

  // The search keeps the notes that have the text.
  let found = run(&script, again.clone(), &[event("input", "query", "friday")]);
  assert_eq!(shown(&script, &found).1, ["Release plan"]);
  let missed = run(&script, again.clone(), &[event("input", "query", "monday")]);
  assert_eq!(shown(&script, &missed).1, Vec::<String>::new());

  // Deleting asks first, and only the confirmation removes the note.
  let chosen = run(&script, again, &[event("select", "note-".to_string().as_str(), "")]);
  assert_eq!(shown(&script, &chosen).1, ["Release plan"]);
  let id = host.0.lock().unwrap().as_ref().unwrap()["notes"][0]["id"].as_str().unwrap().to_string();
  let chosen = run(&script, chosen, &[event("select", &format!("note-{id}"), ""), event("click", "delete", "")]);
  assert!(shown(&script, &chosen).0.contains(&"confirm".to_string()));
  let kept = run(&script, chosen.clone(), &[event("click", "cancel", "")]);
  assert_eq!(shown(&script, &kept).1.len(), 1);
  let removed = run(&script, chosen, &[event("click", "confirm", "")]);
  assert!(shown(&script, &removed).1.is_empty());
  assert_eq!(host.0.lock().unwrap().as_ref().unwrap()["notes"], json!([]));
}

#[test]
fn a_note_nobody_wrote_in_is_not_kept() {
  let host = Arc::new(Saved::default());
  let script = notes(host.clone());
  let state = script.update(&script.init().unwrap(), &event("init", "", "")).unwrap().state;
  let state = run(&script, state, &[event("click", "new", ""), event("click", "new", "")]);
  assert_eq!(state["notes"].as_array().unwrap().len(), 1, "the first, empty note went when the second was started");
}

#[test]
fn the_data_of_a_project_is_kept_in_its_own_file_and_written_whole() {
  let root = std::env::temp_dir().join(format!("ws-notes-data-{}", std::process::id()));
  let first = data_file(&root, "notes", std::path::Path::new("/work/one"));
  let second = data_file(&root, "notes", std::path::Path::new("/work/two"));
  assert_ne!(first, second);
  assert_eq!(read_data(&first).unwrap(), None, "nothing saved yet");
  write_data(&first, &json!({"notes": [1, 2, 3]})).unwrap();
  assert_eq!(read_data(&first).unwrap(), Some(json!({"notes": [1, 2, 3]})));
  assert_eq!(read_data(&second).unwrap(), None);
  let too_big = json!({"text": "x".repeat(ws_extensions::MAX_DATA_BYTES)});
  assert!(write_data(&first, &too_big).is_err(), "a document over the limit is refused");
  assert_eq!(read_data(&first).unwrap(), Some(json!({"notes": [1, 2, 3]})), "and the saved one stays");
  std::fs::remove_dir_all(&root).unwrap();
}
