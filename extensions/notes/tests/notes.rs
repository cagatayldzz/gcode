//! Runs the Notes panel against a host that keeps one document, as the app does for a project.

use serde_json::Value;
use std::sync::Mutex;
use ws_extensions::{Event, Extension as _, Fields, Host, Node, Panel as _, Repository};
use ws_notes::{Notes, NotesPanel};

/// A host with one saved document and no repository.
#[derive(Default)]
struct Saved(Mutex<Option<Value>>);

impl Host for Saved {
  fn repository(&self) -> Option<Repository> {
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

/// Sends events to the panel one after the other.
fn run(panel: &mut NotesPanel, host: &Saved, events: &[Event]) {
  for event in events {
    let event = on_screen(panel, event);
    panel.update(&event, &Fields::default(), host);
  }
}

/// The event as the view would send it: text for `title` or `body` comes from the field that shows now.
fn on_screen(panel: &NotesPanel, event: &Event) -> Event {
  match event {
    Event::Input { id, value } if id == "title" || id == "body" => input(&field(panel, id), value),
    other => other.clone(),
  }
}

/// A click on the control `id`.
fn click(id: &str) -> Event {
  Event::Click(id.into())
}

/// Text typed in the field `id`.
fn input(id: &str, value: &str) -> Event {
  Event::Input { id: id.into(), value: value.into() }
}

/// The id the field `name` (`title` or `body`) of the open note has now.
fn field(panel: &NotesPanel, name: &str) -> String {
  let mut found = String::new();
  if let Some(page) = panel.view().page {
    page.walk(&mut |node| {
      if let Node::Input { id, .. } = node {
        if id.starts_with(name) {
          found = id.clone();
        }
      }
    });
  }
  found
}

/// The ids of the buttons and the titles of the rows of both regions, and whether an editor fills the page.
fn shown(panel: &NotesPanel) -> (Vec<String>, Vec<String>, bool) {
  let view = panel.view();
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

/// The extension describes itself and adds one panel.
#[test]
fn the_extension_contributes_a_panel_without_a_restart() {
  assert_eq!(Notes.info().id, "notes");
  assert!(!Notes.info().restart);
  assert!(Notes.panel().is_some());
}

/// A project with no notes offers to write the first one.
#[test]
fn an_empty_project_offers_a_new_note() {
  let (host, mut panel) = (Saved::default(), NotesPanel::default());
  run(&mut panel, &host, &[Event::Init]);
  let (buttons, titles, _) = shown(&panel);
  assert!(buttons.contains(&"new".to_string()) && titles.is_empty());
}

/// A new note has a title and a description, is kept for the project and read back in a new panel.
#[test]
fn a_note_has_a_title_and_a_description_and_is_kept() {
  let (host, mut panel) = (Saved::default(), NotesPanel::default());
  run(&mut panel, &host, &[Event::Init, click("new")]);
  let (_, _, fills) = shown(&panel);
  assert!(fills, "the editor takes the height of the page");
  run(&mut panel, &host, &[input("title", "Shopping"), input("body", "milk and eggs")]);
  let (_, titles, _) = shown(&panel);
  assert_eq!(titles, ["Shopping"]);
  let mut again = NotesPanel::default();
  run(&mut again, &host, &[Event::Init]);
  assert_eq!(again.notes().len(), 1);
  assert_eq!(again.notes()[0].title, "Shopping");
  assert_eq!(again.notes()[0].text, "milk and eggs");
  assert_eq!(again.badge(), Some(1), "the button counts the notes");
}

/// A note nobody wrote in is gone when the user starts another one.
#[test]
fn an_empty_note_is_not_kept() {
  let (host, mut panel) = (Saved::default(), NotesPanel::default());
  run(&mut panel, &host, &[Event::Init, click("new"), click("new")]);
  assert_eq!(panel.notes().len(), 1, "the first, empty note was dropped");
}

/// The search keeps the notes that have its text, and deleting asks first.
#[test]
fn search_filters_and_deleting_asks_first() {
  let (host, mut panel) = (Saved::default(), NotesPanel::default());
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "alpha")]);
  let first = format!("note-{}", panel.selected());
  run(&mut panel, &host, &[click("new"), input("title", "beta")]);
  run(&mut panel, &host, &[input("query", "alp")]);
  assert_eq!(shown(&panel).1, ["alpha"]);
  run(&mut panel, &host, &[input("query", ""), Event::Select(first)]);
  assert_eq!(panel.notes().len(), 2);
  // Asking and cancelling keeps the note; confirming removes it.
  run(&mut panel, &host, &[click("delete"), click("cancel")]);
  assert_eq!(panel.notes().len(), 2);
  run(&mut panel, &host, &[click("delete"), click("confirm")]);
  assert_eq!(panel.notes().len(), 1);
  assert_eq!(panel.selected(), "");
}

/// A note saved before titles existed gets its first line as the title.
#[test]
fn an_old_note_is_split_into_title_and_description() {
  let host = Saved(Mutex::new(Some(serde_json::json!({ "notes": [{ "id": "a", "text": "Old\nbody", "updated": 1 }] }))));
  let mut panel = NotesPanel::default();
  run(&mut panel, &host, &[Event::Init]);
  assert_eq!((panel.notes()[0].title.as_str(), panel.notes()[0].text.as_str()), ("Old", "body"));
}

/// A pinned note stays at the top of the list, and a duplicate is a new note with the same text.
#[test]
fn notes_can_be_pinned_and_duplicated() {
  let (host, mut panel) = (Saved::default(), NotesPanel::default());
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "first")]);
  let first = format!("note-{}", panel.selected());
  run(&mut panel, &host, &[click("new"), input("title", "second")]);
  run(&mut panel, &host, &[Event::Select(first), click("pin")]);
  assert_eq!(shown(&panel).1, ["first", "second"]);
  run(&mut panel, &host, &[click("duplicate")]);
  assert_eq!(panel.notes().len(), 3);
  assert!(shown(&panel).1.contains(&"first copy".to_string()));
}

/// Pasting a picture stores it through the host and writes a Markdown reference to it into the description.
#[test]
fn an_attached_image_is_referenced_in_the_description() {
  /// A host that also keeps attachments, naming them by their length.
  #[derive(Default)]
  struct WithFiles(Saved);

  impl Host for WithFiles {
    fn repository(&self) -> Option<Repository> {
      None
    }

    fn request(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
      Err("No repository.".into())
    }

    fn load_data(&self) -> Result<Option<Value>, String> {
      self.0.load_data()
    }

    fn save_data(&self, value: Value) -> Result<(), String> {
      self.0.save_data(value)
    }

    fn save_attachment(&self, bytes: &[u8]) -> Result<String, String> {
      Ok(format!("file{}.png", bytes.len()))
    }
  }

  let host = WithFiles::default();
  let mut panel = NotesPanel::default();
  for event in [Event::Init, click("new"), input("body", "Look:")] {
    let event = on_screen(&panel, &event);
    panel.update(&event, &Fields::default(), &host);
  }
  panel.update(&Event::Attach(vec![1, 2, 3]), &Fields::default(), &host);
  assert_eq!(panel.notes()[0].text, "Look:\n![image](attachment:file3.png)\n");
}

/// Reading the notes again keeps the open note, so a refresh does not throw the user out of the editor.
#[test]
fn reading_again_keeps_the_open_note() {
  let host = Saved::default();
  let mut panel = NotesPanel::default();
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "Plan")]);
  let open = panel.selected().to_string();
  run(&mut panel, &host, &[Event::Init]);
  assert_eq!(panel.selected(), open);
}

/// What another writer saved is not overwritten by what is typed over an older state: both are kept.
#[test]
fn a_change_made_elsewhere_is_not_overwritten() {
  let host = Saved::default();
  let mut panel = NotesPanel::default();
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "Plan"), input("body", "first")]);
  elsewhere(&host, "from the phone");
  run(&mut panel, &host, &[input("body", "from the desk")]);
  let mut texts: Vec<_> = panel.notes().iter().map(|note| (note.title.as_str(), note.text.as_str())).collect();
  texts.sort();
  assert_eq!(texts, [("Plan", "from the phone"), ("Plan (conflicted copy)", "from the desk")]);
  // Typing goes on in the copy.
  run(&mut panel, &host, &[input("body", "from the desk, more")]);
  assert_eq!(panel.notes().len(), 2);
}

/// Reading again shows a change made elsewhere in a new field, and typing still on its way from the old one is kept apart.
#[test]
fn reading_again_replaces_a_changed_field() {
  let host = Saved::default();
  let mut panel = NotesPanel::default();
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "Plan"), input("body", "first")]);
  let (title, body) = (field(&panel, "title"), field(&panel, "body"));
  elsewhere(&host, "from the phone");
  run(&mut panel, &host, &[Event::Refresh]);
  assert_eq!(field(&panel, "title"), title);
  assert_ne!(field(&panel, "body"), body);
  run(&mut panel, &host, &[input(&body, "late typing")]);
  assert!(panel.notes().iter().any(|note| note.text == "from the phone"));
  assert!(panel.notes().iter().any(|note| note.text == "late typing"));
}

/// A note that changed since it was shown is not deleted.
#[test]
fn a_changed_note_is_not_deleted() {
  let host = Saved::default();
  let mut panel = NotesPanel::default();
  run(&mut panel, &host, &[Event::Init, click("new"), input("title", "Plan"), click("delete")]);
  elsewhere(&host, "from the phone");
  run(&mut panel, &host, &[click("confirm")]);
  assert_eq!(panel.notes().len(), 1);
  assert_eq!(panel.notes()[0].text, "from the phone");
}

/// Writes the text of the one saved note, as a paired phone would.
fn elsewhere(host: &Saved, text: &str) {
  host.0.lock().unwrap().as_mut().unwrap()["notes"][0]["text"] = text.into();
}
