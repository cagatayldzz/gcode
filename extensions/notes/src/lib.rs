//! Notes: plain notes about the open project, kept on this computer. A list of notes in the sidebar, the chosen note in the main
//! area; the first line of a note is its title. The app keeps one document per project for the extension.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ws_extensions::{
  ago_at, load, now, save, ButtonStyle, Effect, Event, Extension, Fields, Gap, Host, Info, Node, Panel, PanelSpec, TextStyle, Tone, View,
};

/// The longest a title or preview line is, in characters.
const LINE_LIMIT: usize = 80;

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "notes",
  "Notes",
  "Plain notes about the open project, kept on this computer: a list of notes and an editor, as in the Notes app of the Mac.",
  "gcode",
  "0.1.0",
  "icons/notebook-pen.svg",
)
.contributes(&["Activity bar: Notes"]);

/// The Notes extension.
pub struct Notes;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Notes)
}

impl Extension for Notes {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }

  /// The button of the activity bar, with the list of notes in its sidebar and the editor in the main area.
  fn panel(&self) -> Option<PanelSpec> {
    Some(PanelSpec { id: "notes", title: "Notes", icon: "icons/notebook-pen.svg", create: || Box::new(NotesPanel::default()) })
  }
}

/// One note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
  pub id: String,
  pub text: String,
  /// When it was last written, in seconds since 1970.
  pub updated: u64,
}

/// The document kept for a project.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
  notes: Vec<Note>,
}

/// The state of the panel: the notes of the open project and what is chosen among them.
#[derive(Default)]
pub struct NotesPanel {
  notes: Vec<Note>,
  /// The id of the note in the editor; empty for none.
  selected: String,
  /// The text the editor is given when a note is chosen.
  editor: String,
  query: String,
  /// Whether the chosen note is being asked about deleting.
  confirming: bool,
  loaded: bool,
  error: String,
}

impl NotesPanel {
  /// The notes of the panel, newest first.
  pub fn notes(&self) -> &[Note] {
    &self.notes
  }

  /// The id of the chosen note; empty for none.
  pub fn selected(&self) -> &str {
    &self.selected
  }

  /// Reads the notes saved for the open project and forgets what was chosen.
  fn load(&mut self, host: &dyn Host) {
    self.loaded = true;
    self.selected.clear();
    self.editor.clear();
    self.confirming = false;
    match load::<Saved>(host) {
      Ok(saved) => {
        self.notes = saved.unwrap_or_default().notes;
        self.error.clear();
      }
      Err(message) => {
        self.notes.clear();
        self.error = message;
      }
    }
  }

  /// Keeps the notes; a failure is shown in the list instead of being lost.
  fn persist(&mut self, host: &dyn Host) {
    self.error = match save(host, &Saved { notes: self.notes.clone() }) {
      Ok(()) => String::new(),
      Err(message) => message,
    };
  }

  /// Where a note is in the list.
  fn position(&self, id: &str) -> Option<usize> {
    self.notes.iter().position(|note| note.id == id)
  }

  /// A note that nobody wrote in is not kept when the user moves on, as in the Notes app of the Mac.
  fn drop_empty(&mut self, host: &dyn Host) {
    if let Some(at) = self.position(&self.selected).filter(|at| self.notes[*at].text.trim().is_empty()) {
      self.notes.remove(at);
      self.persist(host);
    }
  }

  /// An id no note has yet.
  fn new_id(&self) -> String {
    let base = format!("n{}", now());
    let mut id = base.clone();
    let mut count = 0;
    while self.position(&id).is_some() {
      count += 1;
      id = format!("{base}-{count}");
    }
    id
  }

  /// Starts a note at the top of the list and shows it ready to be written.
  fn create(&mut self, host: &dyn Host) {
    self.drop_empty(host);
    let id = self.new_id();
    self.notes.insert(0, Note { id: id.clone(), text: String::new(), updated: now() });
    self.selected = id;
    self.editor.clear();
    self.confirming = false;
  }

  /// Shows the note `id` in the editor.
  fn choose(&mut self, id: &str, host: &dyn Host) {
    if id == self.selected {
      return;
    }
    self.drop_empty(host);
    // Dropping an empty note may have moved the others, so the note is looked for again.
    let Some(at) = self.position(id) else { return };
    self.selected = id.to_string();
    self.editor = self.notes[at].text.clone();
    self.confirming = false;
  }

  /// Takes what was typed into the note; a note that changed goes to the top of the list.
  fn put_text(&mut self, text: &str, host: &dyn Host) {
    let Some(at) = self.position(&self.selected).filter(|at| self.notes[*at].text != text) else { return };
    let mut note = self.notes.remove(at);
    note.text = text.to_string();
    note.updated = now();
    self.notes.insert(0, note);
    self.persist(host);
  }

  /// Removes the chosen note for good.
  fn delete_selected(&mut self, host: &dyn Host) {
    if let Some(at) = self.position(&self.selected) {
      self.notes.remove(at);
    }
    self.selected.clear();
    self.editor.clear();
    self.confirming = false;
    self.persist(host);
  }

  /// The notes that match the search, as rows.
  fn rows(&self) -> Vec<Node> {
    let query = self.query.trim().to_lowercase();
    self
      .notes
      .iter()
      .filter(|note| query.is_empty() || note.text.to_lowercase().contains(&query))
      .map(|note| {
        Node::item(format!("note-{}", note.id), title(&note.text))
          .subtitle(format!("{} · {}", ago_at(note.updated), preview(&note.text)))
          .selected(note.id == self.selected)
      })
      .collect()
  }

  /// What the list says when there is nothing to list.
  fn nothing(&self) -> Node {
    if !self.error.is_empty() {
      return Node::empty("Cannot keep notes", self.error.clone()).icon("icons/info.svg");
    }
    if !self.query.trim().is_empty() {
      return Node::empty("No match", "No note has this text.").icon("icons/notebook.svg");
    }
    Node::column([
      Node::empty("No notes yet", "Write down what you want to remember about this project.").icon("icons/notebook.svg"),
      Node::row([Node::button("new").label("New note").button_style(ButtonStyle::Primary)]).center(),
    ])
    .gap(Gap::None)
  }

  /// The sidebar: the title with a button for a new note, the search and the list.
  fn sidebar(&self) -> Node {
    let rows = self.rows();
    let body = if !self.loaded {
      Node::spinner("Loading…")
    } else if rows.is_empty() || !self.error.is_empty() {
      self.nothing()
    } else {
      Node::list(rows)
    };
    Node::column([
      Node::column([Node::row([
        Node::text("Notes").style(TextStyle::Bold),
        Node::button("new").icon("icons/square-pen.svg").tooltip("New note").button_style(ButtonStyle::Ghost),
      ])
      .between()])
      .gap(Gap::Small)
      .pad(),
      Node::column([Node::input("query").placeholder("Search notes").live()]).gap(Gap::Small).pad(),
      Node::divider(),
      Node::scroll("notes", [body]),
    ])
    .gap(Gap::None)
  }

  /// The chosen note: when it changed last, a button to delete it, and the text that fills the rest of the area.
  fn page(&self) -> Option<Node> {
    let note = &self.notes[self.position(&self.selected)?];
    let tools = if self.confirming {
      Node::row([
        Node::text("Delete this note?").tone(Tone::Danger),
        Node::button("confirm").label("Delete").button_style(ButtonStyle::Primary),
        Node::button("cancel").label("Cancel"),
      ])
      .gap(Gap::Small)
    } else {
      Node::button("delete").icon("icons/trash.svg").tooltip("Delete note").button_style(ButtonStyle::Ghost)
    };
    Some(
      Node::column([
        Node::row([Node::text(format!("Edited {}", ago_at(note.updated))).style(TextStyle::Small).tone(Tone::Muted), tools]).between(),
        Node::input("body").placeholder("Start writing…").lines(20).live().fill().value(self.editor.clone()),
      ])
      .gap(Gap::Small)
      .pad(),
    )
  }
}

impl Panel for NotesPanel {
  /// Routes an event by control id.
  fn update(&mut self, event: &Event, _: &Fields, host: &dyn Host) -> Vec<Effect> {
    match event {
      Event::Init => self.load(host),
      Event::Input { id, value } if id == "query" => self.query = value.clone(),
      Event::Input { id, value } if id == "body" => self.put_text(value, host),
      Event::Select(id) => {
        if let Some(note) = id.strip_prefix("note-") {
          self.choose(note, host);
        }
      }
      Event::Click(id) => match id.as_str() {
        "new" => self.create(host),
        "delete" if !self.selected.is_empty() => self.confirming = true,
        "cancel" => self.confirming = false,
        "confirm" if self.confirming => self.delete_selected(host),
        _ => {}
      },
      _ => {}
    }
    Vec::new()
  }

  /// Both regions of the extension.
  fn view(&self) -> View {
    View::sidebar(self.sidebar()).page(self.page())
  }
}

/// The first line of a text that has something in it, cut to the length a row has room for.
fn line(text: &str, skip: usize) -> Option<String> {
  text.lines().map(str::trim).filter(|line| !line.is_empty()).nth(skip).map(|line| line.chars().take(LINE_LIMIT).collect())
}

/// The title of a note: its first line with something in it.
fn title(text: &str) -> String {
  line(text, 0).unwrap_or_else(|| "New note".into())
}

/// What follows the title: the next line with something in it.
fn preview(text: &str) -> String {
  line(text, 1).unwrap_or_else(|| "No more text".into())
}
