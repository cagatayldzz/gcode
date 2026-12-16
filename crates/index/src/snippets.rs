//! Snippets: short texts with places to fill in, for a language. Some come with the app; the user's own are read from a JSON file
//! of the same shape (`{"snippets": [{"language", "name", "body"}]}`). In a body `$0` is where the cursor ends up, `${1:text}` is
//! text to replace (the first one is selected) and a tab is one level of indentation.

use serde_json::Value;
use std::{fs, io::Read as _, ops::Range, path::Path};

/// The snippets that come with the app.
const BUILT_IN: &str = include_str!("snippets.json");

/// The largest snippets file read.
const LARGEST_FILE: u64 = 256 * 1024;

/// One snippet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snippet {
  /// The language it is for, as the editor names it (`rust`, `typescript`…).
  pub language: String,
  pub name: String,
  pub body: String,
}

/// The snippets of a language: the user's first, then the built-in ones the user did not replace by name. A missing file adds
/// nothing; a file that cannot be read or understood is an error, so the user learns why their snippets are not there.
pub fn snippets_for(language: &str, user_file: &Path) -> Result<Vec<Snippet>, String> {
  let mut found = match fs::File::open(user_file) {
    Ok(file) => {
      let mut text = String::new();
      file.take(LARGEST_FILE + 1).read_to_string(&mut text).map_err(|error| format!("Could not read the snippets file: {error}"))?;
      if text.len() as u64 > LARGEST_FILE {
        return Err("The snippets file is larger than 256 KB.".into());
      }
      parse(&text).map_err(|error| format!("The snippets file is not valid: {error}"))?
    }
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
    Err(error) => return Err(format!("Could not read the snippets file: {error}")),
  };
  found.retain(|snippet| snippet.language == language);
  for built_in in parse(BUILT_IN)? {
    if built_in.language == language && !found.iter().any(|snippet| snippet.name == built_in.name) {
      found.push(built_in);
    }
  }
  Ok(found)
}

/// Read the snippets of a file's text; every entry needs its three strings.
fn parse(text: &str) -> Result<Vec<Snippet>, String> {
  let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
  let entries = value["snippets"].as_array().ok_or("there is no \"snippets\" list")?;
  entries
    .iter()
    .map(|entry| {
      let field = |name: &str| entry[name].as_str().map(str::to_owned).ok_or(format!("a snippet has no \"{name}\" text"));
      Ok(Snippet { language: field("language")?, name: field("name")?, body: field("body")? })
    })
    .collect()
}

/// The text to insert for a body, and the bytes of it to select. Each new line starts with `indent`, the indentation of the line
/// the snippet is inserted on, and each tab of the body becomes `unit`.
pub fn expand(body: &str, indent: &str, unit: &str) -> (String, Range<usize>) {
  let mut text = String::new();
  let (mut first, mut last): (Option<(u32, Range<usize>)>, Option<usize>) = (None, None);
  let mut rest = body;
  while let Some(character) = rest.chars().next() {
    if let Some((number, default, after)) = placeholder(rest) {
      let start = text.len();
      text.push_str(default);
      if number == 0 {
        last = Some(start);
      } else if first.as_ref().is_none_or(|(lowest, _)| number < *lowest) {
        first = Some((number, start..text.len()));
      }
      rest = after;
      continue;
    }
    match character {
      '\n' => {
        text.push('\n');
        text.push_str(indent);
      }
      '\t' => text.push_str(unit),
      other => text.push(other),
    }
    rest = &rest[character.len_utf8()..];
  }
  let end = last.unwrap_or(text.len());
  let selection = first.map_or(end..end, |(_, range)| range);
  (text, selection)
}

/// A `$1` or `${1:default}` at the start of the text: its number, its default and what follows it. Other dollars are plain text.
fn placeholder(text: &str) -> Option<(u32, &str, &str)> {
  let rest = text.strip_prefix('$')?;
  if let Some(braced) = rest.strip_prefix('{') {
    let (inside, after) = braced.split_once('}')?;
    let (number, default) = inside.split_once(':').unwrap_or((inside, ""));
    return Some((number.parse().ok()?, default, after));
  }
  let digits = rest.len() - rest.trim_start_matches(|character: char| character.is_ascii_digit()).len();
  Some((rest[..digits].parse().ok()?, "", &rest[digits..]))
}
