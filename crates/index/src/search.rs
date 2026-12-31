//! Searching and replacing the text of a project. The desktop's Search panel and a paired phone use the same code, so both find
//! the same matches and write the same replacements. Everything here blocks, so callers run it off their interface thread.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Captures, Regex, RegexBuilder};
use std::{
  borrow::Cow,
  collections::BTreeMap,
  fs,
  io::{self, Read as _, Write},
  ops::Range,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Mutex,
  },
  thread,
};

/// Larger files are neither searched nor replaced in.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// The most bytes of old and new text one replacement plan holds, across all its folders.
const MAX_REPLACEMENT_BYTES: usize = 64 * 1024 * 1024;

/// The most matches that are kept to be shown.
pub const MAX_RESULTS: usize = 10_000;

/// The most previews a search worker holds before it hands them over to be merged.
pub const PREVIEW_BATCH: usize = 256;

/// Counts the intermediate work of a search or a replacement plan, for tests and measurements.
#[derive(Debug, Default)]
pub struct Meter {
  /// The files whose text was read.
  pub files_read: AtomicUsize,
  /// The previews that were built, kept or not.
  pub previews_built: AtomicUsize,
  /// The most previews the merged results held at once, before the surplus was dropped.
  pub previews_peak: AtomicUsize,
  /// The most bytes of old and new text the replacement plan held at once.
  pub bytes_peak: AtomicUsize,
}

/// Why a search or replacement could not be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchError {
  /// The folder to search is not there.
  NotAFolder,
  /// The expression or a path filter cannot be read; the text says why.
  Pattern(String),
  /// The replacement would hold more text than a plan may.
  TooLarge,
  /// The replacement plan was asked to stop before it was complete, so there is none.
  Cancelled,
}

/// Why a reviewed replacement was not written.
#[derive(Debug)]
pub enum ApplyError {
  /// The file is not the one that was reviewed any more.
  Changed,
  /// The disk refused.
  Disk(io::Error),
}

// Reads and writes report through the same type.
impl From<io::Error> for ApplyError {
  /// Keeps what the disk said.
  fn from(error: io::Error) -> Self {
    Self::Disk(error)
  }
}

/// Defines the search pattern and path filters captured for one background request.
#[derive(Clone, Default)]
pub struct Options {
  pub query: String,
  pub case_sensitive: bool,
  pub whole_word: bool,
  pub regex: bool,
  pub include: String,
  pub exclude: String,
}

/// Pairs a rendered snippet with the original file location and highlight range.
#[derive(Clone)]
pub struct Match {
  pub path: PathBuf,
  pub line: usize,
  pub column: usize,
  pub end_column: usize,
  pub preview: String,
  pub highlight: Range<usize>,
}

/// Keeps the displayed matches and full occurrence counts for the result header.
#[derive(Default)]
pub struct Results {
  pub matches: Vec<Match>,
  pub occurrences: usize,
  pub files: usize,
}

/// Compiles the text pattern and path filters once for all searched files.
pub struct Matcher {
  pattern: Regex,
  include: GlobSet,
  exclude: GlobSet,
  /// Whether `$1` and the like in a replacement name groups of the expression.
  expands: bool,
}

impl Matcher {
  /// Build a literal or regular-expression matcher using the requested word and case rules.
  pub fn new(options: &Options) -> Result<Self, SearchError> {
    let source = if options.regex { options.query.clone() } else { regex::escape(&options.query) };
    let source = if options.whole_word { format!(r"\b(?:{source})\b") } else { source };
    let pattern =
      RegexBuilder::new(&source).case_insensitive(!options.case_sensitive).build().map_err(|error| SearchError::Pattern(error.to_string()))?;
    Ok(Self { pattern, include: globs(&options.include)?, exclude: globs(&options.exclude)?, expands: options.regex })
  }

  /// The project's files that the include and exclude patterns let through, in path order. With `index_dir` the list comes from the
  /// project index (the saved one when nothing changed, which needs no walk of the tree); without it the tree is walked.
  fn files(&self, root: &Path, index_dir: Option<&Path>, cancelled: &AtomicBool) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = match index_dir {
      Some(dir) => crate::ProjectIndex::open(dir, root).index.paths().collect(),
      None => ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_path(Path::cmp)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
        // A large tree takes long to walk, so a cancelled search stops here too.
        .take_while(|_| !cancelled.load(Ordering::Relaxed))
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .map(ignore::DirEntry::into_path)
        .collect(),
    };
    all
      .into_iter()
      .filter(|path| {
        let Ok(relative) = path.strip_prefix(root) else { return false };
        (self.include.is_empty() || self.include.is_match(relative)) && !self.exclude.is_match(relative)
      })
      .collect()
  }

  /// One line, without its ending, with every match replaced. With `preserve_case` an all-capital match gets a capital
  /// replacement and an all-small one a small one.
  pub fn replace_line<'a>(&self, content: &'a str, replacement: &str, preserve_case: bool) -> Cow<'a, str> {
    self.pattern.replace_all(content, |captures: &Captures<'_>| self.replaced(captures, replacement, preserve_case))
  }

  /// The text that takes the place of one match.
  fn replaced(&self, captures: &Captures<'_>, replacement: &str, preserve_case: bool) -> String {
    let mut value = String::new();
    if self.expands {
      captures.expand(replacement, &mut value);
    } else {
      value.push_str(replacement);
    }
    if preserve_case {
      let matched = &captures[0];
      if matched.chars().any(char::is_alphabetic) && !matched.chars().any(char::is_lowercase) {
        return value.to_uppercase();
      }
      if matched.chars().any(char::is_alphabetic) && !matched.chars().any(char::is_uppercase) {
        return value.to_lowercase();
      }
    }
    value
  }

  /// The replacement of one file's text, keeping every line ending; `None` when nothing would change.
  pub fn replacement_for(&self, path: &Path, replacement: &str, preserve_case: bool) -> Result<Option<Replacement>, SearchError> {
    let (cancelled, meter) = (AtomicBool::new(false), Meter::default());
    self.replacement_within(path, replacement, preserve_case, &Budget::new(&cancelled, &meter))
  }

  /// `replacement_for` against the budget of a whole plan. Text is reserved before it is held, and the scan stops between matches
  /// once the plan is cancelled or over its budget.
  fn replacement_within(&self, path: &Path, replacement: &str, preserve_case: bool, budget: &Budget<'_>) -> Result<Option<Replacement>, SearchError> {
    budget.check()?;
    let Some(original) = text_file(path) else { return Ok(None) };
    budget.meter.files_read.fetch_add(1, Ordering::Relaxed);
    if !self.pattern.is_match(&original) {
      return Ok(None);
    }
    // The new text is only started at the first match that differs, so an unchanged file never takes from the budget.
    let mut updated: Option<String> = None;
    let (mut copied, mut line_start) = (0, 0);
    for line in original.split_inclusive('\n') {
      budget.check()?;
      for captures in self.pattern.captures_iter(line_content(line)) {
        budget.check()?;
        let value = self.replaced(&captures, replacement, preserve_case);
        let Some(found) = captures.get(0) else { continue };
        if value == found.as_str() {
          continue;
        }
        if updated.is_none() {
          budget.reserve(original.len())?;
        }
        let kept = &original[copied..line_start + found.start()];
        budget.reserve(kept.len() + value.len())?;
        let text = updated.get_or_insert_with(String::new);
        text.push_str(kept);
        text.push_str(&value);
        copied = line_start + found.end();
      }
      line_start += line.len();
    }
    let Some(mut updated) = updated else { return Ok(None) };
    budget.reserve(original.len() - copied)?;
    updated.push_str(&original[copied..]);
    if updated == original {
      budget.release(original.len() + updated.len());
      return Ok(None);
    }
    Ok(Some(Replacement { path: path.to_owned(), original, updated }))
  }

  /// Whether a line, without its ending, has a match.
  pub fn is_match(&self, content: &str) -> bool {
    self.pattern.is_match(content)
  }
}

/// A line without its `\n` or `\r\n`.
pub fn line_content(line: &str) -> &str {
  let content = line.trim_end_matches('\n');
  if line.ends_with("\r\n") {
    content.strip_suffix('\r').unwrap_or(content)
  } else {
    content
  }
}

/// Expand comma-separated path filters to also match the contents of matching directories.
fn globs(value: &str) -> Result<GlobSet, SearchError> {
  let mut builder = GlobSetBuilder::new();
  for pattern in value.split(',').map(str::trim).filter(|pattern| !pattern.is_empty()) {
    let pattern = pattern.trim_start_matches("./").trim_end_matches('/');
    let pattern = if pattern.contains('/') { pattern.to_owned() } else { format!("**/{pattern}") };
    for value in [pattern.clone(), format!("{pattern}/**")] {
      builder.add(GlobBuilder::new(&value).literal_separator(true).build().map_err(|error| SearchError::Pattern(error.to_string()))?);
    }
  }
  builder.build().map_err(|error| SearchError::Pattern(error.to_string()))
}

/// Read eligible UTF-8 files and skip binary or oversized input.
fn text_file(path: &Path) -> Option<String> {
  let mut file = fs::File::open(path).ok()?;
  let length = file.metadata().ok()?.len();
  if length > MAX_FILE_BYTES {
    return None;
  }
  let mut text = String::with_capacity(length as usize);
  file.read_to_string(&mut text).ok()?;
  (!text.contains('\0')).then_some(text)
}

/// Runs `work` on every path, with its place in the list, across worker threads and returns the results in path order.
fn map_files<T: Send>(paths: &[PathBuf], work: impl Fn(usize, &Path) -> T + Sync) -> Vec<T> {
  let workers = thread::available_parallelism().map_or(1, usize::from).min(paths.len());
  if workers <= 1 {
    return paths.iter().enumerate().map(|(index, path)| work(index, path)).collect();
  }
  let next = AtomicUsize::new(0);
  let mut done: Vec<(usize, T)> = thread::scope(|scope| {
    let handles: Vec<_> = (0..workers)
      .map(|_| {
        scope.spawn(|| {
          let mut local = Vec::new();
          loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = paths.get(index) else { break local };
            local.push((index, work(index, path)));
          }
        })
      })
      .collect();
    handles.into_iter().flat_map(|handle| handle.join().expect("search worker panicked")).collect()
  });
  done.sort_unstable_by_key(|(index, _)| *index);
  done.into_iter().map(|(_, value)| value).collect()
}

/// Build a bounded snippet and record both UTF-16 columns of the full match in the original line.
fn preview_match(path: &Path, line: usize, content: &str, start: usize, end: usize) -> Match {
  let context_start = content[..start].char_indices().rev().nth(12).map_or(0, |(offset, _)| offset);
  let context = content[context_start..start].trim_start();
  let prefix = if context_start > 0 { "…" } else { "" };
  let mut preview = String::with_capacity(prefix.len() + context.len() + 240);
  preview.push_str(prefix);
  preview.push_str(context);
  let highlight_start = preview.len();
  preview.extend(content[start..end].chars().take(160));
  let highlight_end = preview.len();
  preview.extend(content[end..].chars().take(70));
  let column = content[..start].encode_utf16().count();
  Match {
    path: path.to_owned(),
    line,
    column,
    end_column: column + content[start..end].encode_utf16().count(),
    preview,
    highlight: highlight_start..highlight_end,
  }
}

/// Reads one file and calls `found` with the line number, line and byte range of each match, returning how many there are. A set
/// `cancelled` stops the scan between lines and matches, so a large dense file does not hold up a superseded search.
fn scan_file(matcher: &Matcher, path: &Path, cancelled: &AtomicBool, meter: &Meter, mut found: impl FnMut(usize, &str, usize, usize)) -> usize {
  let mut occurrences = 0;
  if cancelled.load(Ordering::Relaxed) {
    return occurrences;
  }
  let Some(text) = text_file(path) else { return occurrences };
  meter.files_read.fetch_add(1, Ordering::Relaxed);
  for (line, content) in text.lines().enumerate() {
    if cancelled.load(Ordering::Relaxed) {
      break;
    }
    for matched in matcher.pattern.find_iter(content) {
      if cancelled.load(Ordering::Relaxed) {
        return occurrences;
      }
      occurrences += 1;
      found(line, content, matched.start(), matched.end());
    }
  }
  occurrences
}

/// The first matches in path order, merged while the workers still read, so that the previews held do not grow with the number of
/// matching files.
struct Collector {
  limit: usize,
  /// The last file that may still add a preview; lowered once the limit is reached.
  cutoff: AtomicUsize,
  kept: Mutex<Kept>,
}

/// The previews held by a collector, by the place of their file in path order.
#[derive(Default)]
struct Kept {
  files: BTreeMap<usize, Vec<Match>>,
  total: usize,
}

// Workers add in any order; what is dropped is always the end of the path order, which keeps the result the same on every run.
impl Collector {
  /// A collector that keeps at most `limit` previews.
  fn new(limit: usize) -> Self {
    Self { limit, cutoff: AtomicUsize::new(usize::MAX), kept: Mutex::default() }
  }

  /// Whether a preview of this file can still be among the results.
  fn wants(&self, file: usize) -> bool {
    self.limit > 0 && file <= self.cutoff.load(Ordering::Relaxed)
  }

  /// Takes the next previews of one file, in their order within it, and drops what no longer fits.
  fn add(&self, file: usize, batch: &mut Vec<Match>, meter: &Meter) {
    let mut kept = self.kept.lock().expect("search results poisoned");
    let kept = &mut *kept;
    kept.total += batch.len();
    meter.previews_peak.fetch_max(kept.total, Ordering::Relaxed);
    kept.files.entry(file).or_default().append(batch);
    while kept.total > self.limit {
      let Some(mut last) = kept.files.last_entry() else { break };
      let surplus = kept.total - self.limit;
      if last.get().len() <= surplus {
        kept.total -= last.remove().len();
      } else {
        let length = last.get().len() - surplus;
        last.get_mut().truncate(length);
        kept.total = self.limit;
      }
    }
    if kept.total == self.limit {
      if let Some((&last, _)) = kept.files.last_key_value() {
        self.cutoff.store(last, Ordering::Relaxed);
      }
    }
  }

  /// The kept previews in path order.
  fn into_matches(self) -> Vec<Match> {
    let kept = self.kept.into_inner().expect("search results poisoned");
    let mut matches = Vec::with_capacity(kept.total);
    for mut file in kept.files.into_values() {
      matches.append(&mut file);
    }
    matches
  }
}

/// Hands the matches of each file that has some to `found` as soon as the file is read, in no particular order, with at most
/// `limit` previews per file and the full number of its matches. Once `cancelled` is set, nothing more is read or handed over.
pub fn search_each(
  root: &Path,
  options: &Options,
  limit: usize,
  cancelled: &AtomicBool,
  found: impl Fn(Vec<Match>, usize) + Sync,
) -> Result<(), SearchError> {
  if !root.is_dir() {
    return Err(SearchError::NotAFolder);
  }
  if options.query.is_empty() {
    return Ok(());
  }
  let matcher = Matcher::new(options)?;
  let paths = matcher.files(root, None, cancelled);
  let meter = Meter::default();
  map_files(&paths, |_, path| {
    let mut matches = Vec::new();
    let occurrences = scan_file(&matcher, path, cancelled, &meter, |line, content, start, end| {
      if matches.len() < limit {
        matches.push(preview_match(path, line, content, start, end));
      }
    });
    if occurrences > 0 && !cancelled.load(Ordering::Relaxed) {
      found(matches, occurrences);
    }
  });
  Ok(())
}

/// Search eligible files while checking for cancellation, and give the first matches in path order with the counts of all.
pub fn search(root: &Path, options: &Options, cancelled: &AtomicBool, index_dir: Option<&Path>) -> Result<Results, SearchError> {
  search_up_to(root, options, cancelled, index_dir, MAX_RESULTS, &Meter::default())
}

/// `search`, counting its intermediate work in `meter`.
pub fn search_measured(
  root: &Path,
  options: &Options,
  cancelled: &AtomicBool,
  index_dir: Option<&Path>,
  meter: &Meter,
) -> Result<Results, SearchError> {
  search_up_to(root, options, cancelled, index_dir, MAX_RESULTS, meter)
}

/// Searches one folder, keeping at most `limit` previews.
fn search_up_to(
  root: &Path,
  options: &Options,
  cancelled: &AtomicBool,
  index_dir: Option<&Path>,
  limit: usize,
  meter: &Meter,
) -> Result<Results, SearchError> {
  if !root.is_dir() {
    return Err(SearchError::NotAFolder);
  }
  if options.query.is_empty() {
    return Ok(Results::default());
  }
  let matcher = Matcher::new(options)?;
  let paths: Vec<PathBuf> = matcher.files(root, index_dir, cancelled);
  let collector = Collector::new(limit);
  let counts = map_files(&paths, |file, path| {
    let mut batch = Vec::new();
    let mut built = 0;
    let occurrences = scan_file(&matcher, path, cancelled, meter, |line, content, start, end| {
      // One file never needs more than the limit, and a file past the full results needs only its count.
      if built == limit || !collector.wants(file) {
        return;
      }
      built += 1;
      meter.previews_built.fetch_add(1, Ordering::Relaxed);
      batch.push(preview_match(path, line, content, start, end));
      if batch.len() == PREVIEW_BATCH {
        collector.add(file, &mut batch, meter);
      }
    });
    if !batch.is_empty() {
      collector.add(file, &mut batch, meter);
    }
    occurrences
  });
  let mut results = Results { matches: collector.into_matches(), ..Default::default() };
  for occurrences in counts {
    results.occurrences += occurrences;
    results.files += usize::from(occurrences > 0);
  }
  Ok(results)
}

/// Searches every folder of a window: the first is the project, whose failure fails the search; an added folder that cannot be read
/// is left out.
pub fn search_roots(roots: &[PathBuf], options: &Options, cancelled: &AtomicBool, index_dir: Option<&Path>) -> Result<Results, SearchError> {
  let mut all = Results::default();
  for (at, root) in roots.iter().enumerate() {
    // Only the room that is left is filled; a full list still counts the later folders.
    let mut found = match search_up_to(root, options, cancelled, index_dir, MAX_RESULTS - all.matches.len(), &Meter::default()) {
      Ok(found) => found,
      Err(message) if at == 0 => return Err(message),
      Err(_) => continue,
    };
    all.occurrences += found.occurrences;
    all.files += found.files;
    all.matches.append(&mut found.matches);
  }
  Ok(all)
}

/// Collects the data needed to preview and safely write a project-wide replacement.
pub struct Replacement {
  pub path: PathBuf,
  pub original: String,
  pub updated: String,
}

/// The text one replacement plan may hold, shared by its workers and folders, and its stop request.
struct Budget<'a> {
  used: AtomicUsize,
  exceeded: AtomicBool,
  cancelled: &'a AtomicBool,
  meter: &'a Meter,
}

// Reservations are made before text is held, so the plan never grows past the limit.
impl<'a> Budget<'a> {
  /// An unused budget.
  fn new(cancelled: &'a AtomicBool, meter: &'a Meter) -> Self {
    Self { used: AtomicUsize::new(0), exceeded: AtomicBool::new(false), cancelled, meter }
  }

  /// Fails once the plan is cancelled or over its limit, which ends the work of every worker.
  fn check(&self) -> Result<(), SearchError> {
    if self.cancelled.load(Ordering::Relaxed) {
      return Err(SearchError::Cancelled);
    }
    if self.exceeded.load(Ordering::Relaxed) {
      return Err(SearchError::TooLarge);
    }
    Ok(())
  }

  /// Takes room for `bytes` of old or new text.
  fn reserve(&self, bytes: usize) -> Result<(), SearchError> {
    let used = self.used.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes);
    if used > MAX_REPLACEMENT_BYTES {
      self.used.fetch_sub(bytes, Ordering::Relaxed);
      self.exceeded.store(true, Ordering::Relaxed);
      return Err(SearchError::TooLarge);
    }
    self.meter.bytes_peak.fetch_max(used, Ordering::Relaxed);
    Ok(())
  }

  /// Gives back the room of text that was dropped.
  fn release(&self, bytes: usize) {
    self.used.fetch_sub(bytes, Ordering::Relaxed);
  }
}

/// Prepare the changes and disk versions of one folder that the confirmation will review.
pub fn replacement_plan(
  root: &Path,
  options: &Options,
  replacement: &str,
  preserve_case: bool,
  index_dir: Option<&Path>,
) -> Result<Vec<Replacement>, SearchError> {
  let roots = [root.to_owned()];
  let plan = replacement_plan_roots(&roots, options, replacement, preserve_case, index_dir, &AtomicBool::new(false))?;
  Ok(plan.into_iter().map(|(_, edit)| edit).collect())
}

/// Prepares the changes of every folder of a window under one size limit; each edit keeps the folder it was found in, which the
/// write checks it against. There is either a complete plan or an error.
pub fn replacement_plan_roots(
  roots: &[PathBuf],
  options: &Options,
  replacement: &str,
  preserve_case: bool,
  index_dir: Option<&Path>,
  cancelled: &AtomicBool,
) -> Result<Vec<(PathBuf, Replacement)>, SearchError> {
  replacement_plan_measured(roots, options, replacement, preserve_case, index_dir, cancelled, &Meter::default())
}

/// `replacement_plan_roots`, counting its intermediate work in `meter`.
pub fn replacement_plan_measured(
  roots: &[PathBuf],
  options: &Options,
  replacement: &str,
  preserve_case: bool,
  index_dir: Option<&Path>,
  cancelled: &AtomicBool,
  meter: &Meter,
) -> Result<Vec<(PathBuf, Replacement)>, SearchError> {
  if options.query.is_empty() {
    return Ok(Vec::new());
  }
  let matcher = Matcher::new(options)?;
  let budget = Budget::new(cancelled, meter);
  let mut plan = Vec::new();
  for root in roots {
    budget.check()?;
    let paths: Vec<PathBuf> = matcher.files(root, index_dir, cancelled);
    for edit in map_files(&paths, |_, path| matcher.replacement_within(path, replacement, preserve_case, &budget)) {
      if let Some(edit) = edit? {
        plan.push((root.clone(), edit));
      }
    }
  }
  // A request made while the files were listed leaves a short list, which must not pass as a plan.
  budget.check()?;
  Ok(plan)
}

/// Replace one reviewed file only while its path and contents still match the search snapshot.
pub fn apply_replacement(root: &Path, edit: &Replacement) -> Result<(), ApplyError> {
  let path = &edit.path;
  let metadata = path.symlink_metadata()?;
  if !metadata.is_file() || !path.canonicalize()?.starts_with(root.canonicalize()?) || fs::read_to_string(path)? != edit.original {
    return Err(ApplyError::Changed);
  }
  let parent = path.parent().ok_or(ApplyError::Changed)?;
  let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
  temporary.as_file().set_permissions(metadata.permissions())?;
  temporary.write_all(edit.updated.as_bytes())?;
  // Read again just before the swap, so that a write made meanwhile is not lost.
  if fs::read_to_string(path)? != edit.original {
    return Err(ApplyError::Changed);
  }
  temporary.persist(path).map_err(|error| ApplyError::Disk(error.error))?;
  Ok(())
}
