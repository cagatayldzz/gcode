//! A small stand-in for a language server over the `.ts` files of its folder. A symbol is a word after `const`; positions count
//! UTF-16 units, as the protocol says. It reports `oops` as a problem and offers to fix every one of them. A request on the word
//! `slow` is never answered, and whether it was canceled is told to the next hover.

use serde_json::{json, Value};
use std::{
  collections::HashMap,
  io::{self, BufRead, Write as _},
  path::PathBuf,
};

/// The texts of the files, as the client told them or as they are on disk.
struct Project {
  root: PathBuf,
  open: HashMap<String, String>,
  canceled: usize,
}

// Reading the files.
impl Project {
  /// Every `.ts` file of the folder with its text, sorted by name.
  fn files(&self) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = std::fs::read_dir(&self.root)
      .into_iter()
      .flatten()
      .filter_map(Result::ok)
      .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "ts"))
      .filter_map(|entry| {
        let uri = format!("file://{}", entry.path().display());
        let text = self.open.get(&uri).cloned().or_else(|| std::fs::read_to_string(entry.path()).ok())?;
        Some((uri, text))
      })
      .collect();
    files.sort();
    files
  }

  /// The word at a position of an open file.
  fn word(&self, params: &Value) -> Option<String> {
    let text = self.open.get(params["textDocument"]["uri"].as_str()?)?;
    let line = text.split('\n').nth(params["position"]["line"].as_u64()? as usize)?;
    let column = params["position"]["character"].as_u64()? as usize;
    words(line).into_iter().find(|(start, word)| *start <= column && column <= start + word.encode_utf16().count()).map(|(_, word)| word)
  }

  /// Every place a word is written, as `(uri, line, column, length)`.
  fn places(&self, wanted: &str) -> Vec<(String, usize, usize, usize)> {
    let mut places = Vec::new();
    for (uri, text) in self.files() {
      for (number, line) in text.split('\n').enumerate() {
        for (column, word) in words(line).into_iter().filter(|(_, word)| word == wanted) {
          places.push((uri.clone(), number, column, word.encode_utf16().count()));
        }
      }
    }
    places
  }
}

/// The words of a line with the UTF-16 column each starts at.
fn words(line: &str) -> Vec<(usize, String)> {
  let mut words = Vec::new();
  let (mut column, mut start, mut word) = (0, 0, String::new());
  for character in line.chars().chain([' ']) {
    if character.is_alphanumeric() || character == '_' {
      if word.is_empty() {
        start = column;
      }
      word.push(character);
    } else if !word.is_empty() {
      words.push((start, std::mem::take(&mut word)));
    }
    column += character.len_utf16();
  }
  words
}

/// A protocol range on one line.
fn range(line: usize, column: usize, length: usize) -> Value {
  json!({ "start": { "line": line, "character": column }, "end": { "line": line, "character": column + length } })
}

/// The edit that writes `new` over every place of `old`.
fn replace(project: &Project, old: &str, new: &str) -> Value {
  let mut changes = serde_json::Map::new();
  for (uri, line, column, length) in project.places(old) {
    let edits = changes.entry(uri).or_insert_with(|| json!([]));
    if let Some(edits) = edits.as_array_mut() {
      edits.push(json!({ "range": range(line, column, length), "newText": new }));
    }
  }
  json!({ "changes": changes })
}

/// Reads one framed message.
fn read(input: &mut impl BufRead) -> Option<Value> {
  let mut length = 0;
  loop {
    let mut line = String::new();
    if input.read_line(&mut line).ok()? == 0 {
      return None;
    }
    if line.trim().is_empty() {
      break;
    }
    if let Some(value) = line.strip_prefix("Content-Length:") {
      length = value.trim().parse().ok()?;
    }
  }
  let mut body = vec![0; length];
  input.read_exact(&mut body).ok()?;
  serde_json::from_slice(&body).ok()
}

/// Writes one framed message.
fn write(message: Value) {
  let body = message.to_string();
  let mut output = io::stdout().lock();
  let _ = write!(output, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| output.flush());
}

/// Tells the client the problems of a file.
fn publish(uri: &str, text: &str) {
  let problems: Vec<Value> = text
    .split('\n')
    .enumerate()
    .flat_map(|(number, line)| words(line).into_iter().filter(|(_, word)| word == "oops").map(move |(column, _)| (number, column)))
    .map(|(line, column)| json!({ "range": range(line, column, 4), "severity": 1, "message": "oops is not defined" }))
    .collect();
  write(json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": { "uri": uri, "diagnostics": problems } }));
}

/// Answers requests until the client closes the input.
fn main() {
  let mut input = io::stdin().lock();
  let mut project = Project { root: std::env::current_dir().unwrap_or_default(), open: HashMap::new(), canceled: 0 };
  while let Some(message) = read(&mut input) {
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    match method {
      "textDocument/didOpen" | "textDocument/didChange" => {
        let uri = params["textDocument"]["uri"].as_str().unwrap_or_default().to_string();
        let text = if method.ends_with("didOpen") { &params["textDocument"]["text"] } else { &params["contentChanges"][0]["text"] };
        let text = text.as_str().unwrap_or_default().to_string();
        publish(&uri, &text);
        project.open.insert(uri, text);
      }
      "$/cancelRequest" => project.canceled += 1,
      _ => {}
    }
    let Some(id) = message.get("id").filter(|_| !method.is_empty()) else { continue };
    let word = project.word(params);
    if word.as_deref() == Some("slow") {
      continue;
    }
    let locations = |word: &str| -> Vec<Value> {
      project.places(word).into_iter().map(|(uri, line, column, length)| json!({ "uri": uri, "range": range(line, column, length) })).collect()
    };
    let result = match (method, &word) {
      ("initialize", _) => json!({ "capabilities": { "textDocumentSync": 1 } }),
      // The declaration is the place that follows `const`.
      ("textDocument/definition", Some(word)) => {
        let declared = project.places(word).into_iter().find(|(uri, line, column, _)| {
          let text = project.files().into_iter().find(|(known, _)| known == uri).map(|(_, text)| text).unwrap_or_default();
          let before: String = text
            .split('\n')
            .nth(*line)
            .map(|line| String::from_utf16_lossy(&line.encode_utf16().take(*column).collect::<Vec<_>>()))
            .unwrap_or_default();
          before.ends_with("const ")
        });
        declared.map_or(Value::Null, |(uri, line, column, length)| json!({ "uri": uri, "range": range(line, column, length) }))
      }
      ("textDocument/references", Some(word)) => json!(locations(word)),
      ("textDocument/hover", Some(word)) => {
        json!({ "contents": { "kind": "plaintext", "value": format!("{word}, canceled: {}", project.canceled) } })
      }
      ("textDocument/completion", _) => json!({ "items": [{ "label": "größe", "detail": "const" }] }),
      ("textDocument/rename", Some(word)) => replace(&project, word, params["newName"].as_str().unwrap_or_default()),
      ("textDocument/codeAction", _) if params["context"]["diagnostics"].as_array().is_some_and(|found| !found.is_empty()) => json!([
        { "title": "Replace oops", "kind": "quickfix", "edit": replace(&project, "oops", "fixed") },
        { "title": "Run something", "command": { "title": "Run", "command": "run" } },
      ]),
      ("workspace/symbol", _) => {
        let query = params["query"].as_str().unwrap_or_default();
        let found: Vec<Value> = project
          .files()
          .into_iter()
          .flat_map(|(uri, text)| {
            let mut found = Vec::new();
            for (number, line) in text.split('\n').enumerate() {
              for pair in words(line).windows(2).filter(|pair| pair[0].1 == "const" && pair[1].1.contains(query)) {
                let location = json!({ "uri": uri, "range": range(number, pair[1].0, pair[1].1.encode_utf16().count()) });
                found.push(json!({ "name": pair[1].1, "location": location }));
              }
            }
            found
          })
          .collect();
        json!(found)
      }
      _ => Value::Null,
    };
    write(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
  }
}
