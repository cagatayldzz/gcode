//! Finds the files a reply hands to the user, such as a rendered video or an exported sheet.

use std::path::{Path, PathBuf};

/// The most files one answer offers, so that a reply listing a whole folder does not bury the conversation.
const MOST_FILES: usize = 12;

/// What a file that is handed over is, which decides what a click on its card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deliverable {
  /// Pictures and videos, which the app shows itself.
  Media,
  /// Sounds and documents, which the system's program for them opens.
  Document,
  /// Archives and installers, which are only shown in their folder: opening one unpacks or installs it.
  Package,
}

/// Tells what a path is from its extension. Source and text files give `None`: replies name them to talk about them, not to hand
/// them over. Scripts and programs give `None` too, so that a card never runs one.
pub fn deliverable(path: &Path) -> Option<Deliverable> {
  Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "mov" | "mp4" | "m4v" | "webm" | "mkv" | "avi" => Deliverable::Media,
    "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf"
    | "csv" | "tsv" | "epub" | "svg" | "psd" | "heic" | "tif" | "tiff" => Deliverable::Document,
    "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "dmg" | "pkg" | "apk" | "aab" | "ipa" | "msi" | "exe" | "appimage" | "deb" => {
      Deliverable::Package
    }
    _ => return None,
  })
}

/// The deliverable files a reply names in inline code or as a link, each once and in the order of the text. Relative paths are
/// taken from `folder`. Whether they exist is left to the caller, as this reads nothing from disk.
pub fn mentioned(text: &str, folder: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  // Code blocks hold commands and examples, whose paths are not what the reply hands over.
  let mut fence: Option<&str> = None;
  for line in text.lines() {
    let start = line.trim_start();
    if let Some(open) = fence {
      if start.starts_with(open) {
        fence = None;
      }
      continue;
    }
    if let Some(open) = ["```", "~~~"].into_iter().find(|mark| start.starts_with(mark)) {
      fence = Some(open);
      continue;
    }
    scan_line(line, folder, &mut found);
  }
  found
}

/// Takes the inline code spans and link targets of one line, whichever comes first, so a link written as code stays code.
fn scan_line(mut line: &str, folder: &Path, found: &mut Vec<PathBuf>) {
  loop {
    let code = line.find('`');
    let link = line.find("](");
    match (code, link) {
      (Some(code), link) if link.is_none_or(|link| code < link) => {
        // A span ends at a run of as many backticks as opened it.
        let ticks = line[code..].len() - line[code..].trim_start_matches('`').len();
        let rest = &line[code + ticks..];
        match rest.find(&line[code..code + ticks]) {
          Some(end) => {
            add(code_path(folder, rest[..end].trim()), found);
            line = &rest[end + ticks..];
          }
          None => line = rest,
        }
      }
      (_, Some(link)) => {
        let rest = &line[link + 2..];
        if let Some(target) = link_target(rest) {
          add(crate::markdown_safety::reply_file_path(folder, target), found);
        }
        line = rest;
      }
      _ => return,
    }
  }
}

/// The address at the start of what follows `](`: inside angle brackets, or up to the closing parenthesis without its title.
fn link_target(rest: &str) -> Option<&str> {
  if let Some(bracketed) = rest.strip_prefix('<') {
    return bracketed.split_once('>').map(|(target, _)| target);
  }
  // File names such as "Clip (1).mp4" keep their own parentheses.
  let mut depth = 0;
  let end = rest.char_indices().find_map(|(at, letter)| {
    match letter {
      '(' => depth += 1,
      ')' if depth == 0 => return Some(at),
      ')' => depth -= 1,
      _ => {}
    }
    None
  })?;
  let target = &rest[..end];
  Some(target.split_once(" \"").map_or(target, |(target, _)| target))
}

/// A path written as code is taken as it stands, with `~` for the home folder. Addresses and network paths are not files here.
fn code_path(folder: &Path, text: &str) -> Option<PathBuf> {
  if text.contains("://") || text.starts_with("//") || text.starts_with('\\') || text.contains('\0') {
    return None;
  }
  match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
    (Some(rest), Some(home)) => Some(PathBuf::from(home).join(rest)),
    _ => Some(folder.join(text)),
  }
}

/// Keeps a deliverable that is not listed yet, up to the limit.
fn add(path: Option<PathBuf>, found: &mut Vec<PathBuf>) {
  if let Some(path) = path.filter(|path| deliverable(path).is_some() && !found.contains(path)) {
    if found.len() < MOST_FILES {
      found.push(path);
    }
  }
}
