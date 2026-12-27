//! Notes: plain notes about the open project, kept on this computer. A list of notes in the sidebar, the chosen note in the main
//! area. A note has a title and a description, can be pinned, and shows how long it is. The app keeps one document per project for
//! the extension.

use std::sync::{
  atomic::{AtomicU64, Ordering},
  Arc,
};
use ws_extensions::{
  ago_at, now, ButtonStyle, ContractVersion, Effect, Event, Extension, Fields, Gap, Host, Info, Node, Panel, PanelSpec, TextStyle, Tone, View,
};
pub use ws_notebook::Note;
use ws_notebook::{Notebook, TITLE_LIMIT};

/// Said when what was typed did not fit what another writer had saved meanwhile.
const KEPT_AS_COPY: &str = "This note was changed somewhere else. What you typed is kept in a copy.";

/// Said when a note that was to be deleted had changed meanwhile.
const NOT_DELETED: &str = "This note was changed somewhere else, so it was not deleted.";

/// A number for a text field. A field with a new number is made anew with the text it is given, so that nothing typed for another
/// note or an older state of this one stays in it.
fn next_field() -> u64 {
  static NEXT: AtomicU64 = AtomicU64::new(0);
  NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "notes",
  "Notes",
  "Notes about the open project, kept on this computer: each has a title and a description, and notes can be pinned, searched and duplicated. The activity button shows how many there are.",
  "gcode",
  "0.1.0",
  "icons/notebook-pen.svg",
)
.contributes(&["Activity bar: Notes, with the number of notes"])
.requires(ContractVersion::new(1, 6));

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

/// The state of the panel: the notes of the open project and what is chosen among them.
#[derive(Default)]
pub struct NotesPanel {
  notes: Vec<Note>,
  /// The id of the note in the editor; empty for none.
  selected: String,
  /// The chosen note as the editor holds it, which is what a change is checked against.
  open: Note,
  /// The title the editor is given when a note is chosen.
  editor_title: String,
  /// The description the editor is given when a note is chosen.
  editor: String,
  /// The numbers of the title field and the description field.
  title_field: u64,
  body_field: u64,
  /// The fields that were replaced because the note changed elsewhere, with what they held: typing that was still on its way
  /// from one of them is checked against that.
  replaced: Vec<(u64, Note)>,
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

  /// Reads the notes saved for the open project. The chosen note stays chosen while it is saved; a field whose text was changed
  /// elsewhere is replaced.
  fn load(&mut self, host: &dyn Host) {
    self.loaded = true;
    match host.load_data().and_then(Notebook::read) {
      Ok(book) => {
        self.notes = book.notes;
        self.error.clear();
        self.follow();
      }
      Err(message) => {
        self.notes.clear();
        self.selected.clear();
        self.error = message;
      }
    }
  }

  /// Brings the editor in line with the chosen note as it was just read.
  fn follow(&mut self) {
    if self.selected.is_empty() {
      return;
    }
    let Some(note) = self.position(&self.selected).map(|at| self.notes[at].clone()) else {
      // Deleted elsewhere.
      self.replaced = vec![(self.title_field, self.open.clone()), (self.body_field, self.open.clone())];
      self.selected.clear();
      self.confirming = false;
      return;
    };
    if note.title != self.open.title {
      self.replaced.push((self.title_field, self.open.clone()));
      self.title_field = next_field();
      self.editor_title = note.title.clone();
    }
    if note.text != self.open.text {
      self.replaced.push((self.body_field, self.open.clone()));
      self.body_field = next_field();
      self.editor = note.text.clone();
    }
    self.open = note;
  }

  /// Puts a note in the editor, in fields of its own.
  fn edit_note(&mut self, note: Note) {
    self.selected = note.id.clone();
    self.editor_title = note.title.clone();
    self.editor = note.text.clone();
    self.title_field = next_field();
    self.body_field = next_field();
    self.replaced.clear();
    self.confirming = false;
    self.open = note;
  }

  /// Empties the editor.
  fn close_note(&mut self) {
    self.selected.clear();
    self.replaced.clear();
    self.confirming = false;
  }

  /// Changes the saved notes as one step, starting from what is saved now and not from what the panel last read. `change` says
  /// whether anything is to be written. A failure is shown in the list.
  fn transact<T>(&mut self, host: &dyn Host, mut change: impl FnMut(&mut Notebook) -> (bool, T)) -> Option<T> {
    let mut done = None;
    let result = host.update_data(&mut |saved| {
      let mut book = Notebook::read(saved)?;
      let (write, outcome) = change(&mut book);
      let document = if write { Some(book.document()?) } else { None };
      done = Some((book.notes, outcome));
      Ok(document)
    });
    match result {
      Ok(()) => {
        let (notes, outcome) = done?;
        self.notes = notes;
        self.error.clear();
        Some(outcome)
      }
      Err(message) => {
        self.error = message;
        None
      }
    }
  }

  /// Stores a picture and writes a Markdown reference to it at the end of the description of the chosen note. A failure is shown.
  fn attach(&mut self, bytes: &[u8], host: &dyn Host) -> Vec<Effect> {
    if self.position(&self.selected).is_none() {
      return Vec::new();
    }
    let name = match host.save_attachment(bytes) {
      Ok(name) => name,
      Err(message) => return vec![Effect::Error(message)],
    };
    let mut text = self.open.text.clone();
    if !text.is_empty() && !text.ends_with('\n') {
      text.push('\n');
    }
    text.push_str(&format!("![image](attachment:{name})\n"));
    // The field is only given a text it was not given before, so an equal one needs a new field.
    if self.editor == text {
      self.body_field = next_field();
    }
    self.editor = text.clone();
    let mine = Note { text, ..self.open.clone() };
    self.write(self.open.clone(), mine, host)
  }

  /// Where a note is in the list.
  fn position(&self, id: &str) -> Option<usize> {
    self.notes.iter().position(|note| note.id == id)
  }

  /// A note that nobody wrote in is not kept when the user moves on, as in the Notes app of the Mac.
  fn drop_empty(&mut self, host: &dyn Host) {
    if self.position(&self.selected).is_none() || !self.open.is_blank() {
      return;
    }
    let id = self.selected.clone();
    self.transact(host, |book| {
      // Only while it is still blank where it is saved.
      let before = book.notes.len();
      book.notes.retain(|note| note.id != id || !note.is_blank());
      (book.notes.len() != before, ())
    });
  }

  /// An id no note has yet.
  fn new_id(book: &Notebook) -> String {
    let base = format!("n{}", now());
    let mut id = base.clone();
    let mut count = 0;
    while book.get(&id).is_some() {
      count += 1;
      id = format!("{base}-{count}");
    }
    id
  }

  /// Starts a note at the top of the list and shows it ready to be written.
  fn create(&mut self, host: &dyn Host) {
    self.drop_empty(host);
    let added = self.transact(host, |book| {
      let note = Note { id: Self::new_id(book), updated: now(), ..Note::default() };
      book.insert(note.clone());
      (true, note)
    });
    let Some(note) = added else { return };
    self.edit_note(note);
    // A new note starts in the editor, not in the preview.
    self.preview = false;
  }

  /// Shows the note `id` in the editor.
  fn choose(&mut self, id: &str, host: &dyn Host) {
    if id == self.selected {
      return;
    }
    self.drop_empty(host);
    // Read again, so that the editor starts from what is saved now.
    self.close_note();
    self.load(host);
    if let Some(at) = self.position(id) {
      self.edit_note(self.notes[at].clone());
    }
  }

  /// Takes what was typed into the field with number `field`, which is the title (`title` is true) or the description.
  fn put_text(&mut self, field: u64, text: &str, title: bool, host: &dyn Host) -> Vec<Effect> {
    let current = if title { self.title_field } else { self.body_field };
    let seen = if field == current && !self.selected.is_empty() {
      self.open.clone()
    } else {
      // Typed into a field that has been replaced since: it is checked against what that field held.
      let Some((_, seen)) = self.replaced.iter().find(|(replaced, _)| *replaced == field) else { return Vec::new() };
      seen.clone()
    };
    let mut mine = seen.clone();
    if title {
      mine.title = text.chars().take(TITLE_LIMIT).collect();
    } else {
      mine.text = text.to_string();
    }
    if mine == seen {
      return Vec::new();
    }
    self.write(seen, mine, host)
  }

  /// Saves the words of `mine`, written over `seen`. When the saved note is no longer `seen`, both are kept: what was typed goes
  /// into a new note, which the editor moves to.
  fn write(&mut self, seen: Note, mine: Note, host: &dyn Host) -> Vec<Effect> {
    let written = self.transact(host, |book| match book.edit(&seen.id, &seen.revision(), &mine.title, &mine.text, now()) {
      Ok(note) => (true, (note, false)),
      Err(_) => {
        let title = format!("{} (conflicted copy)", mine.title.trim()).trim().chars().take(TITLE_LIMIT).collect();
        let copy = Note { id: Self::new_id(book), title, text: mine.text.clone(), pinned: false, updated: now() };
        book.insert(copy.clone());
        (true, (copy, true))
      }
    });
    let Some((note, copied)) = written else { return Vec::new() };
    if !copied {
      self.open = note;
      return Vec::new();
    }
    // The title field is replaced to show the name of the copy. The description field keeps the cursor while it holds the text of
    // the copy, which it does unless it had been replaced.
    if self.open.text != seen.text || self.selected != seen.id {
      self.body_field = next_field();
      self.editor = note.text.clone();
    }
    self.title_field = next_field();
    self.editor_title = note.title.clone();
    self.selected = note.id.clone();
    self.replaced.clear();
    self.open = note;
    vec![Effect::Notify(KEPT_AS_COPY.into())]
  }

  /// Pins the chosen note to the top of the list, or lets it go back to its place.
  fn toggle_pin(&mut self, host: &dyn Host) {
    let Some(at) = self.position(&self.selected) else { return };
    let (id, pinned) = (self.selected.clone(), !self.notes[at].pinned);
    self.transact(host, |book| (book.pin(&id, pinned).is_some(), ()));
    self.follow();
  }

  /// Makes a copy of the chosen note and shows the copy.
  fn duplicate(&mut self, host: &dyn Host) {
    let id = self.selected.clone();
    let added = self.transact(host, |book| {
      let Some(mut copy) = book.get(&id).cloned() else { return (false, None) };
      copy.id = Self::new_id(book);
      copy.title = format!("{} copy", copy.title.trim()).trim().chars().take(TITLE_LIMIT).collect();
      copy.pinned = false;
      copy.updated = now();
      book.insert(copy.clone());
      (true, Some(copy))
    });
    if let Some(Some(copy)) = added {
      self.edit_note(copy);
    }
  }

  /// Removes the chosen note for good, unless it changed since it was shown.
  fn delete_selected(&mut self, host: &dyn Host) -> Vec<Effect> {
    let (id, seen) = (self.selected.clone(), self.open.revision());
    let deleted = self.transact(host, |book| {
      let deleted = book.delete(&id, &seen).is_ok();
      (deleted, deleted)
    });
    self.confirming = false;
    match deleted {
      Some(true) => self.close_note(),
      Some(false) => {
        self.follow();
        return vec![Effect::Notify(NOT_DELETED.into())];
      }
      None => {}
    }
    Vec::new()
  }

  /// The notes that match the search, as rows: pinned notes first, then the newest.
  fn rows(&self) -> Vec<Node> {
    ws_notebook::search(&self.notes, &self.query)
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
      // The tab above names the view, so the search field and the button for a new note take the top.
      Node::column([Node::row([
        Node::input("query").placeholder("Search notes").live(),
        Node::button("new").icon("icons/square-pen.svg").tooltip("New note").button_style(ButtonStyle::Ghost),
      ])
      .between()])
      .gap(Gap::Small)
      .pad(),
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
      Node::input(format!("body:{}", self.body_field))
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
        Node::input(format!("title:{}", self.title_field)).placeholder("Title").live().value(self.editor_title.clone()),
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
      Event::Init | Event::Refresh => self.load(host),
      Event::Input { id, value } if id == "query" => self.query = value.clone(),
      Event::Input { id, value } => {
        if let Some((field, title)) = note_field(id) {
          return self.put_text(field, value, title, host);
        }
      }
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
        "confirm" if self.confirming => return self.delete_selected(host),
        _ => {}
      },
      _ => {}
    }
    Vec::new()
  }

  /// While a change to the chosen note is being saved, its row in the list shows a small spinner.
  fn pending(&self, event: &Event) -> Option<&'static str> {
    matches!(event, Event::Input { id, .. } if note_field(id).is_some()).then_some("")
  }

  /// The typed text belongs to the chosen note, whose row shows the spinner.
  fn pending_row(&self, event: &Event) -> Option<String> {
    match event {
      Event::Input { id, .. } if note_field(id).is_some() && !self.selected.is_empty() => Some(format!("note-{}", self.selected)),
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
  Some(note.preview()).filter(|line| !line.is_empty()).unwrap_or_else(|| "No description".into())
}

/// The number of the note field this id names, and whether it is the title.
fn note_field(id: &str) -> Option<(u64, bool)> {
  let (name, number) = id.split_once(':')?;
  let title = match name {
    "title" => true,
    "body" => false,
    _ => return None,
  };
  Some((number.parse().ok()?, title))
}
