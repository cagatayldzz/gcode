//! Designs of a project: each one an HTML file that holds its boards, its pictures and its editor, so that it opens anywhere
//! and any assistant can continue it. This module answers what a design tab asks for; `browser.rs` shows the tab.

use crate::strings::tr;
use serde_json::{json, Value};
use std::{
  path::{Path, PathBuf},
  time::UNIX_EPOCH,
};

/// The start of every address of a design.
const ORIGIN: &str = "design://local";

/// The name, in the project's folder, under which the list of designs is served.
const GALLERY: &str = "_designs";

/// The folder of a project where new designs are made.
const FOLDER: &str = "designs";

/// The frame of a design file.
const SHELL: &str = include_str!("design/shell.html");

/// The editor of a design.
const RUNTIME: &str = include_str!("design/runtime.js");

/// How the editor looks.
const STYLE: &str = include_str!("design/runtime.css");

/// The list of designs.
const LIST: &str = include_str!("design/gallery.html");

/// What the list does.
const LIST_SCRIPT: &str = include_str!("design/gallery.js");

/// The comment that opens the data of a design file.
const DATA_OPEN: &str = "<!--design:data-->";

/// The comment that closes the data of a design file.
const DATA_CLOSE: &str = "<!--/design:data-->";

/// The longest request for a change that is put into a message.
const ASK_LIMIT: usize = 4000;

/// What is answered to a request of a design tab.
pub struct Answer {
  /// The HTTP status.
  pub status: u16,
  /// The content type.
  pub mime: &'static str,
  /// The content.
  pub body: Vec<u8>,
}

impl Answer {
  /// A page.
  fn page(body: impl Into<Vec<u8>>) -> Self {
    Self { status: 200, mime: "text/html; charset=utf-8", body: body.into() }
  }

  /// A piece of text: a value, or why something failed.
  fn text(status: u16, body: impl Into<Vec<u8>>) -> Self {
    Self { status, mime: "text/plain; charset=utf-8", body: body.into() }
  }
}

/// The address of the list of designs of the project at `root`.
pub fn url_of(root: &Path) -> String {
  address(&root.join(GALLERY))
}

/// The address of a file or of the list.
fn address(path: &Path) -> String {
  format!("{ORIGIN}{}", encode(&path.to_string_lossy()))
}

/// The project whose designs an address shows; `None` for any other address.
pub fn root_of(url: &str) -> Option<PathBuf> {
  let path = PathBuf::from(decode(url.strip_prefix(ORIGIN)?.split(['?', '#']).next()?));
  if !path.is_absolute() {
    return None;
  }
  let parent = path.parent()?;
  if path.file_name()? == GALLERY {
    return Some(parent.to_path_buf());
  }
  match is_design(&path) {
    true if parent.file_name().is_some_and(|name| name == FOLDER) => parent.parent().map(Path::to_path_buf),
    true => Some(parent.to_path_buf()),
    false => None,
  }
}

/// Whether a file is a design by its name: `design.html`, `*.design.html`, or an HTML file of the `designs` folder.
fn is_design(path: &Path) -> bool {
  let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
  let in_folder = path.parent().and_then(Path::file_name).is_some_and(|parent| parent == FOLDER);
  name == "design.html" || name.ends_with(".design.html") || (in_folder && name.ends_with(".html"))
}

/// The designs of a project, by path. A link that leads out of the project is left out.
pub fn designs(root: &Path) -> Vec<PathBuf> {
  let Ok(real) = root.canonicalize() else { return Vec::new() };
  let mut found: Vec<PathBuf> = [root.to_path_buf(), root.join(FOLDER)]
    .iter()
    .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
    .map(|entry| entry.path())
    .filter(|path| is_design(path) && path.is_file() && path.canonicalize().is_ok_and(|to| to.starts_with(&real)))
    .collect();
  found.sort();
  found
}

/// Writes a path as the path of an address.
fn encode(path: &str) -> String {
  let mut encoded = String::with_capacity(path.len());
  for byte in path.bytes() {
    match byte {
      b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => encoded.push(char::from(byte)),
      _ => encoded.push_str(&format!("%{byte:02X}")),
    }
  }
  encoded
}

/// Reads the `%XX` sequences of an address back; anything else stays as it is.
fn decode(text: &str) -> String {
  let bytes = text.as_bytes();
  let (mut decoded, mut at) = (Vec::with_capacity(bytes.len()), 0);
  while at < bytes.len() {
    let hex = bytes.get(at + 1..at + 3).and_then(|pair| std::str::from_utf8(pair).ok());
    match (bytes[at], hex.and_then(|pair| u8::from_str_radix(pair, 16).ok())) {
      (b'%', Some(byte)) => {
        decoded.push(byte);
        at += 3;
      }
      (byte, _) => {
        decoded.push(byte);
        at += 1;
      }
    }
  }
  String::from_utf8_lossy(&decoded).into_owned()
}

/// The words of a request for a change, when the request is one.
pub fn asked(query: &str, body: &[u8]) -> Option<String> {
  let text: String = String::from_utf8_lossy(body).chars().take(ASK_LIMIT).collect();
  (query == "ask" && !text.trim().is_empty()).then_some(text)
}

/// Answers one request of a design tab of the project at `root`: `path` and `query` are those of its address. Only the list
/// and the designs of the project are served or written.
pub fn respond(root: &Path, path: &str, query: &str, body: &[u8]) -> Answer {
  let path = PathBuf::from(decode(path));
  if path == root.join(GALLERY) {
    return match query.strip_prefix("new=") {
      Some(name) => match create(root, &decode(name)) {
        Ok(file) => Answer::text(200, address(&file)),
        Err(error) => Answer::text(500, error),
      },
      None => Answer::page(gallery(root)),
    };
  }
  if !designs(root).contains(&path) {
    return Answer::text(404, "No such design.");
  }
  if query == "version" {
    return Answer::text(200, version(&path).to_string());
  }
  if let Some(seen) = query.strip_prefix("save&version=") {
    // Someone else wrote the file since the page was loaded: their work is not written over.
    if seen != version(&path).to_string() {
      return Answer::text(409, "The file changed.");
    }
    return match save(&path, &String::from_utf8_lossy(body)) {
      Ok(()) => Answer::text(200, version(&path).to_string()),
      Err(error) => Answer::text(500, error),
    };
  }
  match std::fs::read_to_string(&path) {
    Ok(text) => {
      let host = json!({ "home": url_of(root), "version": version(&path).to_string() });
      Answer::page(upgrade(&text, &host))
    }
    Err(error) => Answer::text(404, error.to_string()),
  }
}

/// When a file was last written, in nanoseconds; zero when that cannot be read.
fn version(file: &Path) -> u128 {
  let time = std::fs::metadata(file).and_then(|data| data.modified()).ok();
  time.and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |age| age.as_nanos())
}

/// Puts `content` between `open` and the next `close`; the text stays as it is when either is missing.
fn between(text: &str, open: &str, close: &str, content: &str) -> String {
  let Some(from) = text.find(open).map(|at| at + open.len()) else { return text.to_string() };
  let Some(to) = text[from..].find(close).map(|at| from + at) else { return text.to_string() };
  format!("{}{content}{}", &text[..from], &text[to..])
}

/// A design with the editor of this version in place of the one it was saved with, told where it is.
fn upgrade(text: &str, host: &Value) -> String {
  // `<` is written as an escape, so that a folder name cannot end the script.
  let host = host.to_string().replace('<', "\\u003c");
  let styled = between(text, r#"<style id="ui">"#, "</style>", STYLE);
  between(&styled, r#"<script id="runtime">"#, "</script>", &format!("const HOST = {host};{RUNTIME}"))
}

/// Puts new data in place of the data of a design; the rest stays byte for byte.
fn save(file: &Path, data: &str) -> Result<(), String> {
  // Data that would hold the closing comment could not be read back.
  if !data.contains(r#"id="canvas""#) || data.contains(DATA_CLOSE) {
    return Err("The data of the design is not valid.".to_string());
  }
  let text = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
  if !text.contains(DATA_OPEN) || !text.contains(DATA_CLOSE) {
    return Err("This file is not a design.".to_string());
  }
  // Written beside and moved over, so that a failure cannot leave half a design.
  let partial = file.with_extension("html.partial");
  std::fs::write(&partial, between(&text, DATA_OPEN, DATA_CLOSE, &format!("\n{data}\n"))).map_err(|error| error.to_string())?;
  std::fs::rename(&partial, file).map_err(|error| error.to_string())
}

/// Makes an empty design called `name` and gives its file. An existing one is never replaced.
pub fn create(root: &Path, name: &str) -> Result<PathBuf, String> {
  let title: String = name.trim().chars().filter(|letter| !matches!(letter, '<' | '>' | '&' | '"' | '\\')).take(60).collect();
  let slug: String =
    title.to_lowercase().split(|letter: char| !letter.is_alphanumeric()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
  if slug.is_empty() {
    return Err(tr("designNeedsName").to_string());
  }
  let folder = root.join(FOLDER);
  std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
  let file = folder.join(format!("{slug}.design.html"));
  if file.exists() {
    return Err(tr("designExists").to_string());
  }
  let canvas = json!({ "title": title, "pages": [{ "id": "page-1", "name": "Page 1" }], "boards": {}, "notes": [] });
  let data = format!("<script type=\"application/json\" id=\"canvas\">\n{canvas:#}\n</script>");
  // The parts that may hold anything go in last, so that none of them is read as a mark.
  let text = SHELL
    .replace("{title}", &title)
    .replace("{fonts}", "")
    .replace("{assets}", "{}")
    .replace("{data}", &data)
    .replace("{ui}", STYLE)
    .replace("{runtime}", RUNTIME);
  std::fs::write(&file, text).map_err(|error| error.to_string())?;
  Ok(file)
}

/// The list of the designs of a project.
fn gallery(root: &Path) -> String {
  let cards: Vec<Value> = designs(root)
    .iter()
    .map(|file| {
      let text = std::fs::read_to_string(file).unwrap_or_default();
      let title = text.split_once("<title>").and_then(|(_, rest)| rest.split_once("</title>")).map(|(title, _)| title.trim());
      let shown = file.strip_prefix(root).unwrap_or(file).display().to_string();
      json!({ "url": address(file), "file": shown, "title": title.unwrap_or(&shown) })
    })
    .collect();
  let text = json!({ "name": tr("designName"), "create": tr("designNew"), "empty": tr("designEmpty") });
  let data = json!({ "designs": cards, "text": text }).to_string().replace('<', "\\u003c");
  LIST.replace("{script}", LIST_SCRIPT).replace("{data}", &data)
}
