// Notes: plain notes about the open project, kept on this computer. A list of notes in the sidebar, the chosen note in the main area;
// the first line of a note is its title. Needs the `storage` permission: the app keeps one document per project.

// The first state: no notes read yet.
fn init() {
  #{ notes: [], selected: "", editor: "", query: "", confirming: false, loaded: false, error: "" }
}

fn column(children, gap, pad) { #{ kind: "column", children: children, gap: gap, pad: pad } }
fn between(children) { #{ kind: "row", children: children, between: true } }
fn label(text, style, tone) { #{ kind: "text", text: text, style: style, tone: tone } }
fn button(id, text, style) { #{ kind: "button", id: id, label: text, style: style } }
fn icon_button(id, icon, tooltip) { #{ kind: "button", id: id, icon: icon, tooltip: tooltip, style: "ghost" } }
// A string without the space around it (`trim` of Rhai changes the string it is called on and gives nothing back).
fn trimmed(text) { text.trim(); text }
fn empty(icon, title, description) { #{ kind: "empty", icon: icon, title: title, description: description } }

// ---- the notes ----------------------------------------------------------------------------------------------------------------------

// Read the notes saved for the open project.
fn load(state) {
  state.loaded = true;
  state.selected = "";
  state.editor = "";
  state.confirming = false;
  try {
    let data = load_data();
    state.notes = if data == () { [] } else { data.notes };
    state.error = "";
  } catch (err) {
    state.notes = [];
    state.error = err.to_string();
  }
  state
}

// Keep the notes; a failure is shown in the list instead of being lost.
fn persist(state) {
  try {
    save_data(#{ notes: state.notes });
    state.error = "";
  } catch (err) {
    state.error = err.to_string();
  }
  state
}

// Where a note is in the list, or -1.
fn position(state, id) {
  for i in 0..state.notes.len() {
    if state.notes[i].id == id { return i; }
  }
  -1
}

// Functions of a script get a copy of the state, so each one gives the changed state back and the caller takes it.

// A note that nobody wrote in is not kept when the user moves on, as in the Notes app of the Mac.
fn drop_empty(state) {
  let at = position(state, state.selected);
  if at >= 0 && trimmed(state.notes[at].text) == "" {
    state.notes.remove(at);
    state = persist(state);
  }
  state
}

// An id no note has yet.
fn new_id(state) {
  let id = "n" + now();
  let n = 0;
  while position(state, id) >= 0 {
    n += 1;
    id = "n" + now() + "-" + n;
  }
  id
}

// Start a note at the top of the list and show it ready to be written.
fn create(state) {
  state = drop_empty(state);
  let id = new_id(state);
  state.notes.insert(0, #{ id: id, text: "", updated: now() });
  state.selected = id;
  state.editor = "";
  state.confirming = false;
  state
}

// Show the note `id` in the editor.
fn choose(state, id) {
  if id == state.selected { return state; }
  state = drop_empty(state);
  let at = position(state, id);
  if at < 0 { return state; }
  state.selected = id;
  state.editor = state.notes[at].text;
  state.confirming = false;
  state
}

// Take what was typed into the note; a note that changed goes to the top of the list.
fn put_text(state, text) {
  let at = position(state, state.selected);
  if at < 0 || state.notes[at].text == text { return state; }
  let note = state.notes[at];
  note.text = text;
  note.updated = now();
  state.notes.remove(at);
  state.notes.insert(0, note);
  persist(state)
}

// Remove the chosen note for good.
fn delete_selected(state) {
  let at = position(state, state.selected);
  if at >= 0 { state.notes.remove(at); }
  state.selected = "";
  state.editor = "";
  state.confirming = false;
  persist(state)
}

// The title of a note: its first line with something in it.
fn title(text) {
  for line in text.split("\n") {
    let line = trimmed(line);
    if line != "" { return if line.len() > 80 { line.sub_string(0, 80) } else { line }; }
  }
  "New note"
}

// What follows the title: the next line with something in it.
fn preview(text) {
  let found = false;
  for line in text.split("\n") {
    let line = trimmed(line);
    if line == "" { continue; }
    if found { return if line.len() > 80 { line.sub_string(0, 80) } else { line }; }
    found = true;
  }
  "No more text"
}

// ---- events -------------------------------------------------------------------------------------------------------------------------

// Route host events by control ID and return the next state.
fn update(state, event) {
  let kind = event.kind;
  let id = event.id ?? "";
  if kind == "init" { return load(state); }
  if kind == "input" && id == "query" { state.query = event.value; return state; }
  if kind == "input" && id == "body" { return put_text(state, event.value); }
  if kind == "select" && id.starts_with("note-") { return choose(state, id.sub_string(5)); }
  if kind == "click" {
    if id == "new" { return create(state); }
    if id == "delete" && state.selected != "" { state.confirming = true; }
    if id == "cancel" { state.confirming = false; }
    if id == "confirm" && state.confirming { return delete_selected(state); }
  }
  state
}

// ---- what is shown ------------------------------------------------------------------------------------------------------------------

// The notes that match the search, newest first.
fn matching(state) {
  let query = trimmed(state.query).to_lower();
  let found = [];
  for note in state.notes {
    if query != "" && !note.text.to_lower().contains(query) { continue; }
    found.push(#{ kind: "item", id: "note-" + note.id, title: title(note.text), subtitle: age(note.updated) + " · " + preview(note.text), selected: note.id == state.selected });
  }
  found
}

// What the list says when there is nothing to list.
fn nothing(state) {
  if state.error != "" { return column([empty("icons/info.svg", "Cannot keep notes", state.error)], "none", false); }
  if trimmed(state.query) != "" { return column([empty("icons/notebook.svg", "No match", "No note has this text.")], "none", false); }
  column([
    empty("icons/notebook.svg", "No notes yet", "Write down what you want to remember about this project."),
    #{ kind: "row", center: true, children: [button("new", "New note", "primary")] }
  ], "none", false)
}

// The sidebar: the title with a button for a new note, the search and the list.
fn sidebar(state) {
  let found = matching(state);
  let body = if !state.loaded {
    #{ kind: "spinner", text: "Loading…" }
  } else if found.len() == 0 || state.error != "" {
    nothing(state)
  } else {
    #{ kind: "list", children: found }
  };
  column([
    column([between([label("Notes", "bold", "normal"), icon_button("new", "icons/square-pen.svg", "New note")])], "small", true),
    column([#{ kind: "input", id: "query", placeholder: "Search notes", live: true }], "small", true),
    #{ kind: "divider" },
    #{ kind: "scroll", id: "notes", children: [body] }
  ], "none", false)
}

// The chosen note: when it changed last, a button to delete it, and the text that fills the rest of the area.
fn page(state) {
  let at = position(state, state.selected);
  if at < 0 { return (); }
  let tools = if state.confirming {
    #{ kind: "row", gap: "small", children: [label("Delete this note?", "body", "danger"), button("confirm", "Delete", "primary"), button("cancel", "Cancel", "outline")] }
  } else {
    icon_button("delete", "icons/trash.svg", "Delete note")
  };
  column([
    between([label("Edited " + age(state.notes[at].updated), "small", "muted"), tools]),
    #{ kind: "input", id: "body", placeholder: "Start writing…", lines: 20, live: true, fill: true, value: state.editor }
  ], "small", true)
}

// Return both workspace regions to the host after each state update.
fn view(state) {
  #{ sidebar: sidebar(state), page: page(state) }
}
