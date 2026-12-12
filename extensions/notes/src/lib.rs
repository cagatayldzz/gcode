//! Notes: plain notes about the open project, kept on this computer. A list of notes in the sidebar, the chosen note in the main
//! area. A note has a title and a description, can be pinned, and shows how long it is. The app keeps one document per project for
//! the extension.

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
  "Notes about the open project, kept on this computer: each has a title and a description, and notes can be pinned, searched and duplicated. The activity button shows how many there are.",
  "gcode",
  "0.1.0",
  "icons/notebook-pen.svg",
)
.contributes(&["Activity bar: Notes, with the number of notes"]);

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
  /// The short name of the note, shown in the list.
  #[serde(default)]
  pub title: String,
  /// The description: everything the note says besides its title.
  #[serde(default)]
  pub text: String,
  /// Whether the note stays at the top of the list.
  #[serde(default)]
  pub pinned: bool,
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
  /// The title the editor is given when a note is chosen.
  editor_title: String,
  /// The description the editor is given when a note is chosen.
  editor: String,
  query: String,
  /// Whether the chosen note is being asked about deleting.
  confirming: bool,
  /// Whether the description is shown formatted (Markdown with its images) instead of as text to write.
  preview: bool,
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
    let kept = std::mem::take(&mut self.selected);
    self.editor_title.clear();
    self.editor.clear();
    self.confirming = false;
    match load::<Saved>(host) {
      Ok(saved) => {
        self.notes = saved.unwrap_or_default().notes;
        // Notes kept before titles existed have only text: the first line becomes the title and the rest the description.
        for note in self.notes.iter_mut().filter(|note| note.title.is_empty() && !note.text.is_empty()) {
          let text = std::mem::take(&mut note.text);
          let (first, rest) = text.trim_start().split_once('\n').unwrap_or((text.trim_start(), ""));
          note.title = first.trim().chars().take(LINE_LIMIT).collect();
          note.text = rest.trim_start_matches('\n').to_string();
        }
        self.error.clear();
        // Reading again (the repository became known, the view was shown) keeps the note that is open, as long as it is still saved.
        if let Some(note) = self.notes.iter().find(|note| note.id == kept) {
          self.selected = kept;
          self.editor_title = note.title.clone();
          self.editor = note.text.clone();
        }
      }
      Err(message) => {
        self.notes.clear();
        self.error = message;
      }
    }
  }

  /// Stores a picture and writes a Markdown reference to it at the end of the description of the chosen note. A failure is shown.
  fn attach(&mut self, bytes: &[u8], host: &dyn Host) -> Vec<Effect> {
    let Some(at) = self.position(&self.selected) else { return Vec::new() };
    let name = match host.save_attachment(bytes) {
      Ok(name) => name,
      Err(message) => return vec![Effect::Error(message)],
    };
    let mut text = self.notes[at].text.clone();
    if !text.is_empty() && !text.ends_with('\n') {
      text.push('\n');
    }
    text.push_str(&format!("![image](attachment:{name})\n"));
    // The editor is given the new text, so that the field shows the reference that was added.
    self.editor = text.clone();
    self.put_text(&text, false, host);
    Vec::new()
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
    let blank = |note: &Note| note.title.trim().is_empty() && note.text.trim().is_empty();
    if let Some(at) = self.position(&self.selected).filter(|at| blank(&self.notes[*at])) {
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
    self.notes.insert(0, Note { id: id.clone(), title: String::new(), text: String::new(), pinned: false, updated: now() });
    self.selected = id;
    self.editor_title.clear();
    self.editor.clear();
    self.confirming = false;
    // A new note starts in the editor, not in the preview.
    self.preview = false;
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
    self.editor_title = self.notes[at].title.clone();
    self.editor = self.notes[at].text.clone();
    self.confirming = false;
  }

  /// Takes what was typed into the title (`title` is true) or the description of the note; a note that changed goes to the top.
  fn put_text(&mut self, text: &str, title: bool, host: &dyn Host) {
    let Some(at) = self.position(&self.selected).filter(|at| if title { self.notes[*at].title != text } else { self.notes[*at].text != text }) else {
      return;
    };
    let mut note = self.notes.remove(at);
    if title {
      note.title = text.chars().take(LINE_LIMIT).collect();
    } else {
      note.text = text.to_string();
    }
    note.updated = now();
    self.notes.insert(0, note);
    self.persist(host);
  }

  /// Pins the chosen note to the top of the list, or lets it go back to its place.
  fn toggle_pin(&mut self, host: &dyn Host) {
    if let Some(at) = self.position(&self.selected) {
      self.notes[at].pinned = !self.notes[at].pinned;
      self.persist(host);
    }
  }

  /// Makes a copy of the chosen note and shows the copy.
  fn duplicate(&mut self, host: &dyn Host) {
    let Some(at) = self.position(&self.selected) else { return };
    let mut copy = self.notes[at].clone();
    copy.id = self.new_id();
    copy.title = format!("{} copy", copy.title.trim()).trim().chars().take(LINE_LIMIT).collect();
    copy.pinned = false;
    copy.updated = now();
    self.editor_title = copy.title.clone();
    self.editor = copy.text.clone();
    self.selected = copy.id.clone();
    self.notes.insert(0, copy);
    self.confirming = false;
    self.persist(host);
  }

  /// Removes the chosen note for good.
  fn delete_selected(&mut self, host: &dyn Host) {
    if let Some(at) = self.position(&self.selected) {
      self.notes.remove(at);
    }
    self.selected.clear();
    self.editor_title.clear();
    self.editor.clear();
    self.confirming = false;
    self.persist(host);
  }

  /// The notes that match the search, as rows: pinned notes first, then the newest.
  fn rows(&self) -> Vec<Node> {
    let query = self.query.trim().to_lowercase();
    let mut shown: Vec<&Note> = self
      .notes
      .iter()
      .filter(|note| query.is_empty() || note.title.to_lowercase().contains(&query) || note.text.to_lowercase().contains(&query))
      .collect();
    // The sort is stable, so the notes keep their order of recency inside each group.
    shown.sort_by_key(|note| !note.pinned);
    shown
      .into_iter()
      .map(|note| {
        let node = Node::item(format!("note-{}", note.id), title(note)).subtitle(format!("{} · {}", ago_at(note.updated), preview(note)));
        if note.pinned {
          node.icon("icons/pin.svg").selected(note.id == self.selected)
        } else {
          node.selected(note.id == self.selected)
        }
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

  /// The chosen note: its tools, the title, the description that fills the rest of the area, and how long the note is.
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
      Node::row([
        Node::button("preview")
          .icon(if self.preview { "icons/pencil.svg" } else { "icons/eye.svg" })
          .tooltip(if self.preview { "Edit description" } else { "Preview Markdown" })
          .button_style(ButtonStyle::Ghost),
        Node::button("attach").icon("icons/image-plus.svg").tooltip("Add an image (or paste one)").button_style(ButtonStyle::Ghost),
        Node::button("pin")
          .icon(if note.pinned { "icons/pin-off.svg" } else { "icons/pin.svg" })
          .tooltip(if note.pinned { "Unpin note" } else { "Pin note to the top" })
          .button_style(ButtonStyle::Ghost),
        Node::button("duplicate").icon("icons/copy.svg").tooltip("Duplicate note").button_style(ButtonStyle::Ghost),
        Node::button("delete").icon("icons/trash.svg").tooltip("Delete note").button_style(ButtonStyle::Ghost),
      ])
      .gap(Gap::Small)
    };
    let words = note.title.split_whitespace().count() + note.text.split_whitespace().count();
    let characters = note.title.chars().count() + note.text.chars().count();
    // Writing shows the text field, which takes pasted images; previewing shows the same text formatted, with its pictures.
    let body = if self.preview {
      Node::scroll("preview", [Node::column([Node::markdown(note.text.clone())]).pad()])
    } else {
      Node::input("body")
        .placeholder("Description (Markdown). Paste an image to add it.")
        .lines(20)
        .live()
        .fill()
        .attachments()
        .value(self.editor.clone())
    };
    Some(
      Node::column([
        Node::row([Node::text(format!("Edited {}", ago_at(note.updated))).style(TextStyle::Small).tone(Tone::Muted), tools]).between(),
        Node::input("title").placeholder("Title").live().value(self.editor_title.clone()),
        body,
        Node::text(format!("{words} words · {characters} characters")).style(TextStyle::Small).tone(Tone::Muted),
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
      Event::Input { id, value } if id == "title" => self.put_text(value, true, host),
      Event::Input { id, value } if id == "body" => self.put_text(value, false, host),
      Event::Attach(bytes) => return self.attach(bytes, host),
      Event::Select(id) => {
        if let Some(note) = id.strip_prefix("note-") {
          self.choose(note, host);
        }
      }
      Event::Click(id) => match id.as_str() {
        "new" => self.create(host),
        "delete" if !self.selected.is_empty() => self.confirming = true,
        "pin" => self.toggle_pin(host),
        "preview" => self.preview = !self.preview,
        "attach" if !self.selected.is_empty() => return vec![Effect::PickImage],
        "duplicate" => self.duplicate(host),
        "cancel" => self.confirming = false,
        "confirm" if self.confirming => self.delete_selected(host),
        _ => {}
      },
      _ => {}
    }
    Vec::new()
  }

  /// While a change to the chosen note is being saved, its row in the list shows a small spinner.
  fn pending(&self, event: &Event) -> Option<&'static str> {
    matches!(event, Event::Input { id, .. } if id == "title" || id == "body").then_some("")
  }

  /// The typed text belongs to the chosen note, whose row shows the spinner.
  fn pending_row(&self, event: &Event) -> Option<String> {
    match event {
      Event::Input { id, .. } if (id == "title" || id == "body") && !self.selected.is_empty() => Some(format!("note-{}", self.selected)),
      Event::Select(id) | Event::Menu { item: id, .. } => Some(id.clone()),
      _ => None,
    }
  }

  /// Both regions of the extension.
  fn view(&self) -> View {
    View::sidebar(self.sidebar()).page(self.page())
  }

  /// How many notes the open project has, for the activity button.
  fn badge(&self) -> Option<usize> {
    Some(self.notes.len())
  }
}

/// The title of a note, or what stands for it while it has none.
fn title(note: &Note) -> String {
  match note.title.trim() {
    "" => "New note".into(),
    title => title.to_string(),
  }
}

/// What follows the title in the list: the first line of the description.
fn preview(note: &Note) -> String {
  let first = note.text.lines().map(str::trim).find(|line| !line.is_empty());
  first.map_or_else(|| "No description".into(), |line| line.chars().take(LINE_LIMIT).collect())
}
