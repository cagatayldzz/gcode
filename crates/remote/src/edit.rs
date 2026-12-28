//! Opening and saving one file for a phone that edits it. A save names the revision it was made from, so that neither the file
//! on disk nor the unsaved text of the desktop's editor is ever replaced without the user having seen it. The encoding and the
//! line endings of a file are kept, and what a save replaces goes into the same local history as a save on the computer.

use crate::browse::{confined, confined_new, BrowseError};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use ring::digest;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
  fs,
  io::{self, Read as _, Seek as _, SeekFrom},
  path::Path,
};
use ws_storage::{FileVersion, LineEndings, LocalHistory};

/// The largest file that is sent whole and can be edited; a larger one is read a page at a time.
pub const EDIT_LIMIT: u64 = 1024 * 1024;

/// The bytes of one page of a large or binary file.
pub const PAGE: u64 = 200_000;

/// The bytes of one page of a file shown as bytes, which a phone draws sixteen to a row.
pub const BINARY_PAGE: u64 = 16 * 1024;

/// The largest picture that is sent to be shown.
pub const IMAGE_LIMIT: u64 = 8 * 1024 * 1024;

/// How the characters of a text file are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
  #[serde(rename = "utf-8")]
  Utf8,
  /// UTF-8 that starts with a byte order mark.
  #[serde(rename = "utf-8-bom")]
  Utf8Bom,
  /// UTF-16 with its byte order mark, little end first.
  #[serde(rename = "utf-16le")]
  Utf16Le,
  /// UTF-16 with its byte order mark, big end first.
  #[serde(rename = "utf-16be")]
  Utf16Be,
}

/// The line endings a file has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Eol {
  Lf,
  Crlf,
  /// Both occur; the text is passed on as it is.
  Mixed,
}

/// What the desktop knows about a file that its disk contents do not say.
#[derive(Clone, Debug, Default)]
pub struct Desktop {
  /// The text of an editor that has changes it has not saved.
  pub unsaved: Option<String>,
  /// The line endings the project asks saves to use.
  pub endings: LineEndings,
  /// The width of one indentation step.
  pub indent: usize,
  /// Whether indentation is written with tab characters.
  pub tabs: bool,
}

/// A save as the phone asks for it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Edit {
  /// The revision of the file the text was made from; none for a file that was not there.
  #[serde(default)]
  pub base: Option<String>,
  /// The revision of the desktop's unsaved text that the user has seen and decided about.
  #[serde(default)]
  pub unsaved: Option<String>,
  pub encoding: Encoding,
  pub eol: Eol,
  pub text: String,
}

/// Why a file was not saved, other than a conflict.
#[derive(Debug)]
pub enum SaveError {
  Browse(BrowseError),
  /// The file or the text is larger than can be edited.
  TooLarge,
  /// The file does not allow writing.
  ReadOnly,
  Io(io::Error),
}

// Reading a file that was looked for can fail either way.
impl From<BrowseError> for SaveError {
  fn from(error: BrowseError) -> Self {
    Self::Browse(error)
  }
}

// Disk failures keep their reason for the user.
impl From<io::Error> for SaveError {
  fn from(error: io::Error) -> Self {
    Self::Io(error)
  }
}

/// The name of one state of a file's bytes or of a text.
fn revision(bytes: &[u8]) -> String {
  digest::digest(&digest::SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text of a file's bytes and how it is written, without the byte order mark; `None` for bytes that are not text.
fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
  // A byte order mark decides first, since UTF-16 is full of zero bytes that otherwise mean binary.
  let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
    let (pairs, odd) = rest.as_chunks::<2>();
    if !odd.is_empty() {
      return None;
    }
    String::from_utf16(&pairs.iter().map(|&pair| unit(pair)).collect::<Vec<_>>()).ok()
  };
  if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
    return Some((std::str::from_utf8(rest).ok()?.to_string(), Encoding::Utf8Bom));
  }
  if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
    return Some((wide(rest, u16::from_le_bytes)?, Encoding::Utf16Le));
  }
  if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
    return Some((wide(rest, u16::from_be_bytes)?, Encoding::Utf16Be));
  }
  if bytes.contains(&0) {
    return None;
  }
  Some((std::str::from_utf8(bytes).ok()?.to_string(), Encoding::Utf8))
}

/// The bytes a text is written as.
fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
  // A mark the text already starts with is not written twice.
  let text = text.strip_prefix('\u{feff}').unwrap_or(text);
  match encoding {
    Encoding::Utf8 => text.as_bytes().to_vec(),
    Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
    Encoding::Utf16Le => std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
    Encoding::Utf16Be => std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect(),
  }
}

/// The line endings of a text.
fn endings(text: &str) -> Eol {
  let crlf = text.matches("\r\n").count();
  match (crlf, text.matches('\n').count()) {
    (0, _) => Eol::Lf,
    (crlf, all) if crlf == all => Eol::Crlf,
    _ => Eol::Mixed,
  }
}

/// A text as the phone edits it: a file with only `\r\n` is edited with `\n`, and gets its endings back when it is saved.
fn shown(text: &str, eol: Eol) -> String {
  let text = text.strip_prefix('\u{feff}').unwrap_or(text);
  if eol == Eol::Crlf {
    text.replace("\r\n", "\n")
  } else {
    text.to_string()
  }
}

/// A text the phone edited, with the line endings of its file and then those the project asks for.
fn written(text: &str, eol: Eol, setting: LineEndings) -> String {
  let text = if eol == Eol::Crlf { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() };
  setting.encode(&text).into_owned()
}

/// The unsaved text of the desktop's editor, when it differs from what is on disk.
fn unsaved_of(desktop: &Desktop, disk: Option<&str>) -> Option<Value> {
  let text = desktop.unsaved.as_deref()?;
  let text = shown(text, endings(text));
  if disk == Some(text.as_str()) {
    return None;
  }
  Some(json!({ "revision": revision(text.as_bytes()), "text": text }))
}

/// Whether a name is that of a picture the phone can draw.
fn picture(path: &str) -> bool {
  let extension = Path::new(path).extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
  matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "bmp" | "tif" | "tiff" | "ico")
}

/// The bytes from `from` on, at most `length` of them.
fn read_at(path: &Path, from: u64, length: u64) -> io::Result<Vec<u8>> {
  let mut file = fs::File::open(path)?;
  file.seek(SeekFrom::Start(from))?;
  let mut bytes = Vec::new();
  file.take(length).read_to_end(&mut bytes)?;
  Ok(bytes)
}

/// Where the text of a page starts: after the first line break at or past `at`, so that no line is split, or between two
/// characters when a line is longer than a page.
fn page_start(path: &Path, at: u64, size: u64) -> io::Result<u64> {
  if at == 0 || at >= size {
    return Ok(at.min(size));
  }
  // Reading from the byte before finds a break that ends exactly at the boundary.
  let bytes = read_at(path, at - 1, PAGE)?;
  Ok(match bytes.iter().position(|&byte| byte == b'\n') {
    Some(found) => at + found as u64,
    None => at + bytes.iter().skip(1).position(|&byte| byte & 0xC0 != 0x80).unwrap_or(0) as u64,
  })
}

/// A file too large to edit, or one that is not text: a page of it.
fn paged(path: &Path, size: u64, page: u64, text: bool) -> Result<Value, BrowseError> {
  let missing = |_| BrowseError::Missing;
  let step = if text { PAGE } else { BINARY_PAGE };
  let pages = size.div_ceil(step).max(1);
  let page = page.min(pages - 1);
  if text {
    let from = page_start(path, page * step, size).map_err(missing)?;
    let to = page_start(path, (page + 1) * step, size).map_err(missing)?;
    let bytes = read_at(path, from, to - from).map_err(missing)?;
    if !bytes.contains(&0) {
      if let Ok(text) = std::str::from_utf8(&bytes) {
        return Ok(json!({ "kind": "text", "text": text, "editable": false, "size": size, "page": page, "pages": pages }));
      }
    }
    // Not text after all, which the first page may not have told.
    return paged(path, size, page, false);
  }
  let bytes = read_at(path, page * step, step).map_err(missing)?;
  Ok(json!({ "kind": "binary", "data": STANDARD.encode(bytes), "offset": page * step, "size": size, "page": page, "pages": pages }))
}

/// One file as the phone shows it: its whole text with its revision when it can be edited, a picture, or a page of anything
/// larger or not text.
pub fn buffer(root: &Path, relative: &str, page: u64, desktop: &Desktop) -> Result<Value, BrowseError> {
  let path = confined(root, relative)?;
  let metadata = fs::metadata(&path).map_err(|_| BrowseError::Missing)?;
  if !metadata.is_file() {
    return Err(BrowseError::Missing);
  }
  let size = metadata.len();
  if picture(relative) && size <= IMAGE_LIMIT {
    let bytes = fs::read(&path).map_err(|_| BrowseError::Missing)?;
    return Ok(json!({ "kind": "image", "data": STANDARD.encode(bytes), "size": size }));
  }
  if size > EDIT_LIMIT {
    let start = read_at(&path, 0, PAGE).map_err(|_| BrowseError::Missing)?;
    return paged(&path, size, page, !start.contains(&0));
  }
  let bytes = fs::read(&path).map_err(|_| BrowseError::Missing)?;
  let Some((text, encoding)) = decode(&bytes) else {
    return paged(&path, size, page, false);
  };
  let eol = endings(&text);
  let text = shown(&text, eol);
  let mut answer = json!({
    "kind": "text",
    "revision": revision(&bytes),
    "encoding": encoding,
    "eol": eol,
    "editable": !metadata.permissions().readonly(),
    "indent": { "size": desktop.indent.max(1), "tabs": desktop.tabs },
    "size": size,
    "page": 0,
    "pages": 1,
  });
  if let Some(unsaved) = unsaved_of(desktop, Some(&text)) {
    answer["unsaved"] = unsaved;
  }
  answer["text"] = text.into();
  Ok(answer)
}

/// Writes what the phone edited, if the file and the desktop's editor are still as the phone saw them. A conflict answers with
/// what is there now, and changes nothing.
pub fn save(root: &Path, relative: &str, edit: &Edit, desktop: &Desktop, history: Option<&LocalHistory>) -> Result<Value, SaveError> {
  // A file that was deleted meanwhile may be made again, but only where a file could be read.
  let (target, exists) = match confined(root, relative) {
    Ok(target) => (target, true),
    Err(_) => (confined_new(root, relative)?, false),
  };
  let current = if exists {
    let metadata = fs::metadata(&target)?;
    if !metadata.is_file() {
      return Err(BrowseError::Missing.into());
    }
    if metadata.permissions().readonly() {
      return Err(SaveError::ReadOnly);
    }
    if metadata.len() > EDIT_LIMIT {
      return Err(SaveError::TooLarge);
    }
    Some(fs::read(&target)?)
  } else {
    None
  };
  let bytes = encode(&written(&edit.text, edit.eol, desktop.endings), edit.encoding);
  if bytes.len() as u64 > EDIT_LIMIT {
    return Err(SaveError::TooLarge);
  }
  // Saving what is there already is done, which also answers a request that is sent again after its answer was lost.
  if current.as_ref() == Some(&bytes) {
    return Ok(json!({ "saved": true, "revision": revision(&bytes) }));
  }
  let decoded = current.as_deref().and_then(decode);
  let disk = decoded.as_ref().map(|(text, _)| shown(text, endings(text)));
  let unsaved = unsaved_of(desktop, disk.as_deref());
  let unseen = unsaved.as_ref().is_some_and(|unsaved| unsaved["revision"].as_str() != edit.unsaved.as_deref());
  if current.as_deref().map(revision) != edit.base || unseen {
    return conflict(current.as_deref(), unsaved);
  }
  // History is a convenience: a save never fails because a copy could not be kept.
  if let Some(Err(error)) = history.map(|history| history.record(&root.join(relative))) {
    ws_activity::error("history", || error.to_string());
  }
  let expected = current.as_deref().map(|current| FileVersion::from_contents(&target, current));
  if !ws_storage::write_if_current(&target, &bytes, expected.as_ref())? {
    // Something else wrote between the look and the write.
    let now = fs::read(&target).ok();
    return conflict(now.as_deref(), unsaved);
  }
  Ok(json!({ "saved": true, "revision": revision(&bytes) }))
}

/// The answer to a save that was not made, with what is there now.
fn conflict(current: Option<&[u8]>, unsaved: Option<Value>) -> Result<Value, SaveError> {
  let mut answer = json!({ "saved": false });
  match current {
    // No disk version: the file was deleted.
    None => {}
    Some(bytes) => {
      let Some((text, encoding)) = decode(bytes) else {
        return Err(BrowseError::Binary.into());
      };
      let eol = endings(&text);
      answer["current"] = json!({ "text": shown(&text, eol), "revision": revision(bytes), "encoding": encoding, "eol": eol });
    }
  }
  if let Some(unsaved) = unsaved {
    answer["unsaved"] = unsaved;
  }
  Ok(answer)
}

/// The earlier versions of a file that saves replaced, newest first.
pub fn versions(root: &Path, relative: &str, history: &LocalHistory) -> Result<Value, BrowseError> {
  confined(root, relative).or_else(|_| confined_new(root, relative))?;
  let listed = history.versions(&root.join(relative)).map_err(|_| BrowseError::Missing)?;
  let listed: Vec<Value> = listed.iter().map(|version| json!({ "saved": version.saved_at as u64, "size": version.size })).collect();
  Ok(json!({ "versions": listed }))
}

/// The text of one earlier version.
pub fn version(root: &Path, relative: &str, saved: u64, history: &LocalHistory) -> Result<Value, BrowseError> {
  confined(root, relative).or_else(|_| confined_new(root, relative))?;
  let bytes = history.read(&root.join(relative), saved.into()).map_err(|_| BrowseError::Missing)?;
  let (text, _) = decode(&bytes).ok_or(BrowseError::Binary)?;
  Ok(json!({ "text": shown(&text, endings(&text)) }))
}
