//! Searching and replacing across a folder for a phone. A search is sent as it finds, on a connection of its own, and ends when
//! the phone closes it. A replacement is previewed with the revision of every file it would change, and writes only the files
//! the phone names, and only while they still have the revision it saw.

use crate::{
  browse::confined,
  review::fingerprint,
  server::{left, send},
};
use rustls::{ServerConnection, StreamOwned};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
  io,
  net::TcpStream,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError},
  },
  thread,
  time::{Duration, Instant},
};
use ws_index::search::{self, ApplyError, Match, Matcher, Options, SearchError};

/// The most matches of one search that are sent; a phone cannot show more to any use.
pub const MATCH_LIMIT: usize = 2_000;

/// The most files one preview lists. A larger replacement is made in several rounds.
pub const REPLACE_FILES: usize = 200;

/// The most changed lines of one file that are shown in a preview.
const PREVIEW_LINES: usize = 20;

/// The most characters of a shown line.
const LINE_CHARS: usize = 200;

/// The most matches in one line of the connection.
const BATCH: usize = 100;

/// How often a quiet search looks whether the phone is still there.
const LOOK_PAUSE: Duration = Duration::from_millis(100);

/// How long a search that finds nothing stays silent before it says that it is still at work.
const PING_PAUSE: Duration = Duration::from_secs(10);

/// What to look for, as the desktop's Search panel takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct SearchQuery {
  pub query: String,
  #[serde(default)]
  pub case_sensitive: bool,
  #[serde(default)]
  pub whole_word: bool,
  #[serde(default)]
  pub regex: bool,
  /// Comma-separated path patterns; empty lets every path through.
  #[serde(default)]
  pub include: String,
  #[serde(default)]
  pub exclude: String,
}

// Handing the query to the engine.
impl SearchQuery {
  /// The engine's options.
  fn options(&self) -> Options {
    Options {
      query: self.query.clone(),
      case_sensitive: self.case_sensitive,
      whole_word: self.whole_word,
      regex: self.regex,
      include: self.include.clone(),
      exclude: self.exclude.clone(),
    }
  }
}

/// A file of a preview that the user agreed to have replaced.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Reviewed {
  pub path: String,
  pub revision: String,
}

/// Why a search or a replacement could not be done, as a sentence for the phone.
pub fn search_words(error: &SearchError) -> String {
  match error {
    SearchError::NotAFolder => "The folder is not there any more.".to_string(),
    SearchError::Pattern(reason) => format!("The search cannot be read: {reason}"),
    SearchError::TooLarge => "The replacement is too large. Limit the search to fewer files.".to_string(),
    SearchError::Cancelled => "The replacement was stopped.".to_string(),
  }
}

/// A path below the folder, with `/` between its parts.
fn relative(root: &Path, path: &Path) -> String {
  path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// A match as it is sent: the line's text around it, and the match apart so that it can be marked.
fn sent(root: &Path, found: &Match) -> Value {
  let range = found.highlight.clone();
  json!({
    "path": relative(root, &found.path),
    "line": found.line + 1,
    "column": found.column,
    "before": &found.preview[..range.start],
    "match": &found.preview[range.clone()],
    "after": &found.preview[range.end..],
  })
}

/// Sends the matches as they are found, in lines of `matches`, and ends with `done` or `error`. Returns as soon as the phone
/// has closed the connection, and stops reading files then.
pub(crate) fn stream(stream: &mut StreamOwned<ServerConnection, TcpStream>, id: &Value, root: &Path, query: &SearchQuery) -> io::Result<()> {
  let cancelled = AtomicBool::new(false);
  let options = query.options();
  thread::scope(|scope| {
    // A short queue holds the search back when the phone takes the lines slowly.
    let (found, matches) = mpsc::sync_channel::<(Vec<Match>, usize)>(16);
    let cancel = &cancelled;
    let options = &options;
    let search = scope.spawn(move || {
      search::search_each(root, options, MATCH_LIMIT, cancel, |matches, occurrences| {
        // The receiver is gone once the phone is; nothing more is read then.
        if found.send((matches, occurrences)).is_err() {
          cancel.store(true, Ordering::Relaxed);
        }
      })
    });
    let pass = || -> io::Result<Option<(usize, usize, bool)>> {
      // The receiver is owned here, so that leaving early wakes a search that waits for room.
      let matches = matches;
      let (mut files, mut occurrences, mut sent_matches, mut truncated) = (0, 0, 0, false);
      let mut batch = Vec::new();
      let mut told = Instant::now();
      loop {
        let next = matches.recv_timeout(LOOK_PAUSE);
        if left(&stream.sock)? {
          return Ok(None);
        }
        let ended = matches!(next, Err(RecvTimeoutError::Disconnected));
        if let Ok((found, count)) = next {
          files += 1;
          occurrences += count;
          let room = MATCH_LIMIT - sent_matches;
          truncated |= count > room.min(found.len());
          sent_matches += found.len().min(room);
          batch.extend(found.iter().take(room).map(|found| sent(root, found)));
        }
        let full = sent_matches == MATCH_LIMIT;
        if !batch.is_empty() && (batch.len() >= BATCH || ended || full || told.elapsed() >= LOOK_PAUSE) {
          for part in batch.chunks(BATCH) {
            send(stream, &json!({ "id": id, "matches": part }))?;
          }
          batch.clear();
          told = Instant::now();
        } else if told.elapsed() >= PING_PAUSE {
          send(stream, &json!({ "id": id, "ping": true }))?;
          told = Instant::now();
        }
        if full {
          return Ok(Some((files, occurrences, true)));
        }
        if ended {
          return Ok(Some((files, occurrences, truncated)));
        }
      }
    };
    let passed = pass();
    cancelled.store(true, Ordering::Relaxed);
    let searched = search.join().expect("search thread panicked");
    let Some((files, occurrences, truncated)) = passed? else { return Ok(()) };
    match searched {
      Ok(()) => send(stream, &json!({ "id": id, "done": { "files": files, "occurrences": occurrences, "truncated": truncated } })),
      Err(error) => send(stream, &json!({ "id": id, "error": search_words(&error) })),
    }
  })
}

/// The start of a line as it is shown.
fn shown(line: &str) -> String {
  line.chars().take(LINE_CHARS).collect()
}

/// What a replacement would change, without changing it: each file with its revision and its first changed lines.
pub fn replace_preview(root: &Path, query: &SearchQuery, replacement: &str, preserve_case: bool) -> Result<Value, SearchError> {
  let options = query.options();
  let matcher = Matcher::new(&options)?;
  let plan = search::replacement_plan(root, &options, replacement, preserve_case, None)?;
  let truncated = plan.len() > REPLACE_FILES;
  let files: Vec<Value> = plan
    .iter()
    .take(REPLACE_FILES)
    .map(|edit| {
      let mut changed = edit.original.lines().enumerate().filter(|(_, line)| matcher.is_match(line));
      let lines: Vec<Value> = changed
        .by_ref()
        .take(PREVIEW_LINES)
        .map(|(number, line)| {
          let after = matcher.replace_line(line, replacement, preserve_case);
          json!({ "line": number + 1, "before": shown(line), "after": shown(&after) })
        })
        .collect();
      let more = changed.count();
      json!({ "path": relative(root, &edit.path), "revision": fingerprint(&edit.original), "lines": lines, "more": more })
    })
    .collect();
  Ok(json!({ "files": files, "truncated": truncated }))
}

/// Writes the replacement into the reviewed files. A file that changed since its preview, or that the desktop holds unsaved text
/// of (`unsaved`), is left as it is and listed with the reason.
pub fn replace(
  root: &Path,
  query: &SearchQuery,
  replacement: &str,
  preserve_case: bool,
  files: &[Reviewed],
  unsaved: &[PathBuf],
) -> Result<Value, SearchError> {
  let matcher = Matcher::new(&query.options())?;
  let root = root.canonicalize().map_err(|_| SearchError::NotAFolder)?;
  let held: Vec<PathBuf> = unsaved.iter().filter_map(|path| path.canonicalize().ok()).collect();
  let (mut written, mut failed) = (Vec::new(), Vec::new());
  for file in files {
    match replace_one(&root, &matcher, replacement, preserve_case, file, &held) {
      Ok(()) => written.push(file.path.clone()),
      Err(reason) => failed.push(json!({ "path": file.path, "reason": reason })),
    }
  }
  Ok(json!({ "written": written, "failed": failed }))
}

/// Writes one reviewed file, or says in a word why not: `changed`, `unsaved` or `failed`.
fn replace_one(
  root: &Path,
  matcher: &Matcher,
  replacement: &str,
  preserve_case: bool,
  file: &Reviewed,
  held: &[PathBuf],
) -> Result<(), &'static str> {
  let path = confined(root, &file.path).map_err(|_| "changed")?;
  // A link is not what was reviewed: the search does not follow one.
  if root.join(&file.path).symlink_metadata().is_ok_and(|metadata| metadata.is_symlink()) {
    return Err("changed");
  }
  if held.contains(&path) {
    return Err("unsaved");
  }
  let edit = matcher.replacement_for(&path, replacement, preserve_case).map_err(|_| "failed")?.ok_or("changed")?;
  if fingerprint(&edit.original) != file.revision {
    return Err("changed");
  }
  search::apply_replacement(root, &edit).map_err(|error| match error {
    ApplyError::Changed => "changed",
    ApplyError::Disk(_) => "failed",
  })
}
