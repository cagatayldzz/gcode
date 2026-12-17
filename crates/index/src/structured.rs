//! Reading files for the structured viewers: JSON as a tree, CSV and TSV as a table, anything binary as hexadecimal. Every
//! reader is bounded, so a huge or hostile file costs a fixed amount and says that it was cut.

use serde_json::Value;
use std::{fs, io::Read as _, path::Path};

/// Documents larger than this are not parsed into a tree or a table.
pub const LARGEST_DOCUMENT: usize = 1024 * 1024;

/// The most entries of a JSON tree.
pub const MAX_NODES: usize = 10_000;

/// The most rows and columns of a table.
pub const MAX_ROWS: usize = 5_000;
pub const MAX_COLUMNS: usize = 100;

/// How many bytes of a binary file the hexadecimal view shows.
pub const MAX_HEX_BYTES: usize = 256 * 1024;

/// How many bytes are read to tell text from binary.
const SNIFF_BYTES: usize = 8 * 1024;

/// The longest text of one value or cell; the rest is replaced by an ellipsis.
const MAX_TEXT: usize = 200;

/// Which structured viewer a file has.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
  Json,
  /// A table with this delimiter.
  Table(char),
}

impl Format {
  /// The viewer for a file name, by its extension.
  pub fn for_path(path: &Path) -> Option<Self> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
      "json" => Some(Self::Json),
      "csv" => Some(Self::Table(',')),
      "tsv" | "tab" => Some(Self::Table('\t')),
      _ => None,
    }
  }
}

/// One entry of a JSON tree, in document order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Node {
  pub depth: usize,
  /// The member name or array index; empty for the document itself.
  pub key: String,
  /// The value of a leaf, or the size of an object or array.
  pub value: String,
  /// Whether it has entries under it.
  pub branch: bool,
}

/// The entries of a tree and whether some were left out.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Tree {
  pub nodes: Vec<Node>,
  pub truncated: bool,
}

/// The rows of a table and whether some rows or columns were left out.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Table {
  pub rows: Vec<Vec<String>>,
  pub truncated: bool,
}

/// Reads a JSON document into a flat tree.
pub fn json_tree(text: &str) -> Result<Tree, String> {
  if text.len() > LARGEST_DOCUMENT {
    return Err("This document is too large for the tree view (1 MB limit).".into());
  }
  let value: Value = serde_json::from_str(text).map_err(|error| format!("Not valid JSON: {error}"))?;
  let mut tree = Tree::default();
  push_node(&mut tree, 0, String::new(), &value);
  Ok(tree)
}

/// Adds a value and everything under it; the parser's own depth limit bounds the recursion.
fn push_node(tree: &mut Tree, depth: usize, key: String, value: &Value) {
  if tree.nodes.len() >= MAX_NODES {
    tree.truncated = true;
    return;
  }
  let (summary, branch) = match value {
    Value::Object(members) => (format!("{{{}}}", members.len()), !members.is_empty()),
    Value::Array(items) => (format!("[{}]", items.len()), !items.is_empty()),
    Value::String(text) => (format!("\"{}\"", shortened(text)), false),
    other => (other.to_string(), false),
  };
  tree.nodes.push(Node { depth, key: shortened(&key), value: summary, branch });
  match value {
    Value::Object(members) => members.iter().for_each(|(key, value)| push_node(tree, depth + 1, key.clone(), value)),
    Value::Array(items) => items.iter().enumerate().for_each(|(index, value)| push_node(tree, depth + 1, index.to_string(), value)),
    _ => {}
  }
}

/// Reads delimited text: fields may be quoted, a quote inside is doubled and a quoted field may hold line breaks.
pub fn table(text: &str, delimiter: char) -> Result<Table, String> {
  if text.len() > LARGEST_DOCUMENT {
    return Err("This document is too large for the table view (1 MB limit).".into());
  }
  let mut table = Table::default();
  let (mut row, mut field, mut quoted) = (Vec::new(), String::new(), false);
  // Whether the current field was opened with a quote. A quoted empty field (`""`) decodes to no text, so the text alone cannot tell
  // that a record exists at the end of the input.
  let mut opened_with_quote = false;
  let mut characters = text.strip_prefix('\u{feff}').unwrap_or(text).chars().peekable();
  while let Some(character) = characters.next() {
    if quoted {
      match character {
        '"' if characters.peek() == Some(&'"') => {
          characters.next();
          field.push('"');
        }
        '"' => quoted = false,
        other => field.push(other),
      }
      continue;
    }
    match character {
      '"' if field.is_empty() => {
        quoted = true;
        opened_with_quote = true;
      }
      '\r' if characters.peek() == Some(&'\n') => {}
      '\n' => {
        opened_with_quote = false;
        push_field(&mut table, &mut row, &mut field);
        table.rows.push(std::mem::take(&mut row));
        if table.rows.len() >= MAX_ROWS && characters.peek().is_some() {
          table.truncated = true;
          return Ok(table);
        }
      }
      other if other == delimiter => {
        opened_with_quote = false;
        push_field(&mut table, &mut row, &mut field);
      }
      other => field.push(other),
    }
  }
  if quoted {
    return Err("A quoted field is not closed.".into());
  }
  // A final record without a line break still counts when its only content is a quoted empty field.
  if !row.is_empty() || !field.is_empty() || opened_with_quote {
    push_field(&mut table, &mut row, &mut field);
    table.rows.push(row);
  }
  Ok(table)
}

/// Ends a field of the current row, within the column limit.
fn push_field(table: &mut Table, row: &mut Vec<String>, field: &mut String) {
  if row.len() < MAX_COLUMNS {
    row.push(shortened(field));
  } else {
    table.truncated = true;
  }
  field.clear();
}

/// A text cut to what one row can show.
fn shortened(text: &str) -> String {
  match text.char_indices().nth(MAX_TEXT) {
    Some((end, _)) => format!("{}…", &text[..end]),
    None => text.to_owned(),
  }
}

/// Whether a file is not text: its beginning holds a zero byte or is not UTF-8. A file that cannot be read is not called binary,
/// so opening it reports why.
pub fn is_binary_file(path: &Path) -> bool {
  let mut start = Vec::new();
  let read = fs::File::open(path).and_then(|file| file.take(SNIFF_BYTES as u64).read_to_end(&mut start));
  if read.is_err() {
    return false;
  }
  if start.contains(&0) {
    return true;
  }
  match std::str::from_utf8(&start) {
    Ok(_) => false,
    // A character cut at the end of what was read is not a sign of anything.
    Err(error) => error.error_len().is_some() || start.len() < SNIFF_BYTES,
  }
}

/// The first bytes of a file and its whole size.
pub fn read_start(path: &Path) -> std::io::Result<(Vec<u8>, u64)> {
  let file = fs::File::open(path)?;
  let metadata = file.metadata()?;
  if !metadata.is_file() {
    return Err(std::io::Error::other("not a regular file"));
  }
  let mut bytes = Vec::new();
  file.take(MAX_HEX_BYTES as u64).read_to_end(&mut bytes)?;
  Ok((bytes, metadata.len()))
}

/// One row of the hexadecimal view: the offset, sixteen bytes and the printable characters among them.
pub fn hex_line(bytes: &[u8], row: usize) -> String {
  let offset = row * 16;
  let slice = bytes.get(offset..).map_or(&[][..], |rest| &rest[..rest.len().min(16)]);
  let mut line = format!("{offset:08x} ");
  for index in 0..16 {
    if index == 8 {
      line.push(' ');
    }
    match slice.get(index) {
      Some(byte) => line.push_str(&format!(" {byte:02x}")),
      None => line.push_str("   "),
    }
  }
  line.push_str("  ");
  line.extend(slice.iter().map(|&byte| if byte.is_ascii_graphic() || byte == b' ' { byte as char } else { '.' }));
  line
}
