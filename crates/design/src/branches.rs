//! Branches of a design: a copy under `designs/<name>.branches/` that is changed while the design itself, its main
//! version, stays as it is. Beside each branch lies the state it started from (`<branch>.base`), so that merging can tell
//! what the branch changed from what main changed since.

use crate::{
  assets::{add, REFERENCE},
  Document, EXTENSION,
};
use serde_json::Value;
use std::{
  fs,
  path::{Path, PathBuf},
  sync::Arc,
};

/// The extension of the folder of a design's branches.
const FOLDER: &str = "branches";

/// The extension of the state a branch started from.
const BASE: &str = "base";

/// Whose version is taken where both changed the same thing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
  /// The main version's.
  Main,
  /// The branch's.
  Branch,
}

/// What asking for a merge came to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Merge {
  /// The branch is in main and gone.
  Done,
  /// Both changed these, so nothing was written; a side has to be chosen.
  Conflicts(Vec<String>),
}

/// The name of the branch a file is, if it is one.
pub fn name_of(file: &Path) -> Option<&str> {
  file.parent()?.extension().filter(|extension| *extension == FOLDER)?;
  file.file_stem()?.to_str()
}

/// The main version of the design a file belongs to: the file itself unless it is a branch.
pub fn main_of(file: &Path) -> PathBuf {
  match (name_of(file), file.parent()) {
    (Some(_), Some(folder)) => folder.with_extension(EXTENSION),
    _ => file.to_path_buf(),
  }
}

/// The file of a branch of the design at `main`.
pub fn path(main: &Path, name: &str) -> PathBuf {
  main.with_extension(FOLDER).join(format!("{name}.{EXTENSION}"))
}

/// The branches of the design at `main`, by name.
pub fn list(main: &Path) -> Vec<String> {
  let mut names: Vec<String> = fs::read_dir(main.with_extension(FOLDER))
    .into_iter()
    .flatten()
    .flatten()
    .map(|entry| entry.path())
    .filter(|file| file.extension().is_some_and(|extension| extension == EXTENSION) && file.is_file())
    .filter_map(|file| name_of(&file).map(str::to_string))
    .collect();
  names.sort();
  names
}

/// A branch name that is not taken.
pub fn free_name(main: &Path) -> String {
  (1..).map(|number| format!("branch-{number}")).find(|name| !path(main, name).exists()).unwrap_or_default()
}

/// Makes a branch of the design that `from` is a version of, starting as `document`, and gives its file. Branching off a
/// branch keeps that branch's starting state, so that merging the new one brings both sets of changes.
pub fn create(from: &Path, document: &Document, name: &str) -> Result<PathBuf, String> {
  let name = name.trim();
  if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) {
    return Err(format!("`{name}` cannot be the name of a branch."));
  }
  let main = main_of(from);
  let file = path(&main, name);
  if file.exists() {
    return Err(format!("A branch named `{name}` exists."));
  }
  let base = match name_of(from) {
    Some(_) => fs::read_to_string(from.with_extension(BASE)).map_err(|error| error.to_string())?,
    None => document.value.to_string(),
  };
  fs::create_dir_all(main.with_extension(FOLDER)).map_err(|error| error.to_string())?;
  fs::write(file.with_extension(BASE), base).map_err(|error| error.to_string())?;
  document.save(&file)?;
  Ok(file)
}

/// Takes a branch away.
pub fn delete(main: &Path, name: &str) -> Result<(), String> {
  let file = path(main, name);
  fs::remove_file(&file).map_err(|error| error.to_string())?;
  let _ = fs::remove_file(file.with_extension(BASE));
  // The folder goes with its last branch.
  let _ = fs::remove_dir(main.with_extension(FOLDER));
  Ok(())
}

/// Brings the changes of a branch into the main version and removes the branch. Boards and pages are merged one by one;
/// where both sides changed one, `prefer` decides, and without it nothing is written.
pub fn merge(main: &Path, name: &str, prefer: Option<Side>) -> Result<Merge, String> {
  let branch = path(main, name);
  let base: Value =
    fs::read_to_string(branch.with_extension(BASE)).and_then(|text| Ok(serde_json::from_str(&text)?)).map_err(|error| error.to_string())?;
  let mut ours = Document::load(main)?;
  let mut theirs = Document::load(&branch)?;
  ours.embed(main);
  theirs.embed(&branch);

  // Both may have added a different picture under one name; the branch's gets another.
  let mut assets = ours.assets.as_ref().clone();
  for (name, data) in theirs.assets.iter() {
    let kept = add(&mut assets, name, data.clone());
    if kept != *name {
      rename(&mut theirs.value, &format!("{REFERENCE}{name}"), &format!("{REFERENCE}{kept}"));
    }
  }
  separate(&base, &ours.value, &mut theirs.value);

  let mut conflicts = Vec::new();
  let value = merge_document(&base, &ours.value, &theirs.value, prefer.unwrap_or(Side::Main), &mut conflicts);
  if prefer.is_none() && !conflicts.is_empty() {
    return Ok(Merge::Conflicts(conflicts));
  }
  Document { value, assets: Arc::new(assets) }.save(main)?;
  delete(main, name)?;
  Ok(Merge::Done)
}

/// Writes `to` wherever a string is exactly `from`.
fn rename(value: &mut Value, from: &str, to: &str) {
  match value {
    Value::String(text) if text == from => *text = to.to_string(),
    Value::Array(list) => list.iter_mut().for_each(|value| rename(value, from, to)),
    Value::Object(object) => object.values_mut().for_each(|value| rename(value, from, to)),
    _ => {}
  }
}

/// The entry of a list with an id.
fn entry<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
  list.as_array()?.iter().find(|entry| entry["id"] == id)
}

/// Gives a new id to a page or board the branch added under an id main added something else under, since both are meant
/// to stay.
fn separate(base: &Value, ours: &Value, theirs: &mut Value) {
  for list in ["pages", "boards"] {
    let clashing: Vec<String> = theirs[list]
      .as_array()
      .into_iter()
      .flatten()
      .filter_map(|entry_of| {
        let id = entry_of["id"].as_str()?;
        let other = entry(&ours[list], id)?;
        (entry(&base[list], id).is_none() && other != entry_of).then(|| id.to_string())
      })
      .collect();
    for id in clashing {
      let free = (2..)
        .map(|number| format!("{id}-{number}"))
        .find(|free| entry(&ours[list], free).is_none() && entry(&theirs[list], free).is_none())
        .unwrap_or_default();
      for added in theirs[list].as_array_mut().into_iter().flatten().filter(|added| added["id"] == id.as_str()) {
        added["id"] = Value::String(free.clone());
      }
      if list == "pages" {
        for field in ["boards", "notes"] {
          for on_page in theirs[field].as_array_mut().into_iter().flatten().filter(|on_page| on_page["page"] == id.as_str()) {
            on_page["page"] = Value::String(free.clone());
          }
        }
      }
    }
  }
}

/// One value as the three states have it: the side that changed it wins, and `prefer` where both did. `None` is a value
/// that is not there.
fn pick<'a>(
  [base, ours, theirs]: [Option<&'a Value>; 3],
  prefer: Side,
  name: impl FnOnce() -> String,
  conflicts: &mut Vec<String>,
) -> Option<&'a Value> {
  if theirs == base || ours == theirs {
    ours
  } else if ours == base {
    theirs
  } else {
    conflicts.push(name());
    match prefer {
      Side::Main => ours,
      Side::Branch => theirs,
    }
  }
}

/// A list of pages or boards merged entry by entry: main's order, then what the branch added.
fn merge_list(lists: [&Value; 3], prefer: Side, conflicts: &mut Vec<String>) -> Value {
  let [base, ours, theirs] = lists;
  let mut ids: Vec<&str> = Vec::new();
  for id in ours.as_array().into_iter().chain(theirs.as_array()).flatten().filter_map(|entry| entry["id"].as_str()) {
    if !ids.contains(&id) {
      ids.push(id);
    }
  }
  let merged = ids.into_iter().filter_map(|id| {
    let states = [entry(base, id), entry(ours, id), entry(theirs, id)];
    let name = || states.iter().flatten().find_map(|state| state["title"].as_str().or(state["name"].as_str())).unwrap_or(id).to_string();
    pick(states, prefer, name, conflicts).cloned()
  });
  Value::Array(merged.collect())
}

/// The three states of a document merged.
fn merge_document(base: &Value, ours: &Value, theirs: &Value, prefer: Side, conflicts: &mut Vec<String>) -> Value {
  let mut keys: Vec<&String> = Vec::new();
  for key in ours.as_object().into_iter().chain(theirs.as_object()).flat_map(|object| object.keys()) {
    if !keys.contains(&key) {
      keys.push(key);
    }
  }
  let mut merged = serde_json::Map::new();
  for key in keys {
    if key == "pages" || key == "boards" {
      merged.insert(key.clone(), merge_list([&base[key], &ours[key], &theirs[key]], prefer, conflicts));
    } else if let Some(value) = pick([base.get(key), ours.get(key), theirs.get(key)], prefer, || key.clone(), conflicts) {
      merged.insert(key.clone(), value.clone());
    }
  }
  Value::Object(merged)
}
