//! What a paired phone does with extensions: it lists and switches them, and reads and changes the notes of a listed project.
//! Notes are changed through the same locked document as the Notes view, and each change of the words or a deletion names the
//! revision the phone was looking at, so that neither side overwrites the other.

use crate::extensions::{self, Entry};
use crate::host;
use crate::remote_views::{listed, Job};
use crate::strings::tr;
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_extensions::{now, CONTRACT};
use ws_notebook::{Note, Notebook};
use ws_remote::Method;

/// The id of the Notes extension, which also names the folder of its data.
const NOTES: &str = "notes";

/// The longest id a phone may give a note.
const ID_LIMIT: usize = 64;

/// Whether the request changes notes, so that the views showing them have to read them again.
pub(crate) fn writes_notes(method: &Method) -> bool {
  matches!(method, Method::CreateNote { .. } | Method::EditNote { .. } | Method::PinNote { .. } | Method::DeleteNote { .. })
}

/// Has every window read the notes again.
pub(crate) fn notes_changed(cx: &mut App) {
  for (_, workspace) in host::windows(cx) {
    workspace.update(cx, |workspace, cx| workspace.remote_refresh_extension(NOTES, cx));
  }
}

/// The work for a request about extensions or notes; `None` for every other request.
pub(crate) fn job(method: &Method, cx: &App) -> Option<Result<Job, String>> {
  Some(match method {
    Method::Extensions { project } => list(project.as_deref(), cx),
    Method::Notes { project, query } => {
      let query = query.clone();
      notes_file(project, cx).map(|file| Box::new(move || search(&file, &query)) as Job)
    }
    Method::Note { project, note } => {
      let id = note.clone();
      notes_file(project, cx).map(|file| Box::new(move || read(&file, &id)) as Job)
    }
    Method::CreateNote { project, note, title, text } => {
      let note = Note { id: note.clone(), title: title.clone(), text: text.clone(), pinned: false, updated: 0 };
      notes_file(project, cx).map(|file| Box::new(move || create(&file, note)) as Job)
    }
    Method::EditNote { project, note, revision, title, text } => {
      let (id, seen, title, text) = (note.clone(), revision.clone(), title.clone(), text.clone());
      notes_file(project, cx).map(|file| {
        Box::new(move || {
          change(&file, |book| match book.edit(&id, &seen, &title, &text, now()) {
            Ok(note) => (true, Ok(told(&note))),
            Err(conflict) => (false, Ok(refused(conflict.current.as_ref()))),
          })
        }) as Job
      })
    }
    Method::PinNote { project, note, pinned } => {
      let (id, pinned) = (note.clone(), *pinned);
      notes_file(project, cx).map(|file| {
        Box::new(move || {
          change(&file, |book| match book.pin(&id, pinned) {
            Some(note) => (true, Ok(told(&note))),
            None => (false, Err(tr("remoteNoteGone").to_string())),
          })
        }) as Job
      })
    }
    Method::DeleteNote { project, note, revision } => {
      let (id, seen) = (note.clone(), revision.clone());
      notes_file(project, cx).map(|file| {
        Box::new(move || {
          change(&file, |book| match book.delete(&id, &seen) {
            Ok(()) => (true, Ok(json!({}))),
            Err(conflict) => (false, Ok(refused(conflict.current.as_ref()))),
          })
        }) as Job
      })
    }
    _ => return None,
  })
}

/// The file that holds the notes of a listed project, while Notes is switched on. When windows of several profiles list the
/// project, the same one is chosen every time.
fn notes_file(project: &str, cx: &App) -> Result<PathBuf, String> {
  if !extensions::is_active(NOTES, cx) {
    return Err(tr("remoteNotesOff").to_string());
  }
  listed(project, cx)?;
  let root = host::windows(cx)
    .into_iter()
    .filter_map(|(_, workspace)| {
      let workspace = workspace.read(cx);
      workspace.remote_projects().iter().any(|(path, _)| path == project).then(|| workspace.remote_data_root())
    })
    .min()
    .ok_or_else(|| tr("remoteNoProject").to_string())?;
  Ok(ws_extensions::data_file(&root, NOTES, Path::new(project)))
}

/// The extensions with what keeps each from being switched, and whether the project recommends it.
fn list(project: Option<&str>, cx: &App) -> Result<Job, String> {
  if let Some(project) = project {
    listed(project, cx)?;
  }
  let project = project.map(PathBuf::from);
  let entries = extensions::all_entries(cx);
  Ok(Box::new(move || {
    // The project's file is read here, off the interface thread.
    let recommended = project.map(|project| ws_storage::ProjectConfig::load(&project).recommended_extensions).unwrap_or_default();
    let listed: Vec<Value> = entries.iter().map(|entry| described(entry, &recommended)).collect();
    Ok(json!({ "extensions": listed }))
  }))
}

/// One extension as the phone shows it.
fn described(entry: &Entry, recommended: &[String]) -> Value {
  let info = entry.info;
  let supported = CONTRACT.supports(info.contract);
  let requirement = if info.planned {
    Some(tr("extensionsComingSoon"))
  } else if !supported {
    Some(tr("remoteNeedsNewerApp"))
  } else if info.restart {
    Some(tr("remoteAfterRestart"))
  } else {
    None
  };
  json!({
    "id": info.id,
    "name": tr(info.name),
    "description": tr(info.description),
    "enabled": entry.enabled,
    // Switching off stays possible for one this app cannot run.
    "switchable": !info.planned && (supported || entry.enabled),
    "recommended": recommended.iter().any(|id| id == info.id || id == info.formerly),
    "restartDue": entry.restart_due,
    "requirement": requirement,
  })
}

/// The rows of the notes that have `query`.
fn search(file: &Path, query: &str) -> Result<Value, String> {
  let book = Notebook::read(ws_extensions::read_data(file)?)?;
  let notes: Vec<Value> = book
    .search(query)
    .into_iter()
    .map(|note| json!({ "id": note.id, "title": note.title, "preview": note.preview(), "pinned": note.pinned, "updated": note.updated }))
    .collect();
  Ok(json!({ "notes": notes }))
}

/// One note.
fn read(file: &Path, id: &str) -> Result<Value, String> {
  let book = Notebook::read(ws_extensions::read_data(file)?)?;
  book.get(id).map(told).ok_or_else(|| tr("remoteNoteGone").to_string())
}

/// Adds the note of a phone. The same note sent again is answered as if it was just added.
fn create(file: &Path, mut note: Note) -> Result<Value, String> {
  if note.id.is_empty() || note.id.len() > ID_LIMIT || !note.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
    return Err(tr("remoteNoteId").to_string());
  }
  note.updated = now();
  change(file, |book| match book.get(&note.id) {
    Some(known) if known.revision() == note.revision() => (false, Ok(told(known))),
    Some(known) => (false, Ok(refused(Some(known)))),
    None => {
      book.insert(note.clone());
      (true, Ok(told(&book.notes[0])))
    }
  })
}

/// Changes the notes as one step; `edit` says whether anything is to be written, and what to answer.
fn change(file: &Path, mut edit: impl FnMut(&mut Notebook) -> (bool, Result<Value, String>)) -> Result<Value, String> {
  let mut answer = Err(tr("remoteNoteGone").to_string());
  ws_extensions::update_data(file, &mut |saved| {
    let mut book = Notebook::read(saved)?;
    let (write, outcome) = edit(&mut book);
    answer = outcome;
    write.then(|| book.document()).transpose()
  })?;
  answer
}

/// A note with the name of what it says now.
fn told(note: &Note) -> Value {
  json!({ "note": {
    "id": note.id,
    "title": note.title,
    "text": note.text,
    "pinned": note.pinned,
    "updated": note.updated,
    "revision": note.revision(),
  } })
}

/// The answer to a change that was not made, with the note as it is now, if it still exists.
fn refused(current: Option<&Note>) -> Value {
  let mut answer = current.map_or_else(|| json!({}), told);
  answer["conflict"] = true.into();
  answer
}
