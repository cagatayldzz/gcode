//! What a phone asks a project's language server: problems, completions, hover text, symbols, definitions, references, and the
//! previews of renames and Quick Fixes. The servers here are the phone's own, told only what is on disk, so that nothing a phone does
//! can touch unsaved text in an editor of the computer. The application decides whether a folder is trusted and which servers are
//! switched on; this only does what it is told.

use crate::{browse, review::fingerprint, BrowseError, Cancel, LanguageAction};
use futures::{channel::oneshot, StreamExt as _};
use serde_json::{json, Value};
use std::{
  collections::HashMap,
  path::{Component, Path, PathBuf},
  sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
  thread,
  time::{Duration, Instant},
};
use ws_language::{FileEdits, Preview, Problem, Server, ServerKey, ServerSettings, Session, StdDisk, UpdateKind};

/// The most servers kept running for phones; the one unused longest gives way.
const SERVERS: usize = 4;

/// The most files one server is told about; the one asked about longest ago is closed.
const DOCUMENTS: usize = 16;

/// A server no phone has asked for this long is stopped.
const IDLE: Duration = Duration::from_secs(300);

/// How often idle servers are looked for.
const IDLE_CHECK: Duration = Duration::from_secs(30);

/// The longest one request takes, a little less than the connection waits for its answer.
const PATIENCE: Duration = Duration::from_secs(17);

/// The longest a server is given to report on a file before the answer says that it has not.
const REPORT_PATIENCE: Duration = Duration::from_secs(5);

/// How often a wait looks for its answer and for the phone having given up.
const POLL: Duration = Duration::from_millis(20);

/// The most entries of any list sent to a phone.
const LIST_LIMIT: usize = 100;

/// The most characters of hover text.
const HOVER_LIMIT: usize = 4_000;

/// The most Quick Fixes offered at once.
const FIX_LIMIT: usize = 10;

/// The most files one edit may touch and still be reviewed on a phone.
const EDIT_FILES: usize = 50;

/// The most text of one edit's preview. A larger one cannot be read on a phone, so it is not offered.
const EDIT_TEXT: usize = 60_000;

/// The largest file an edit is applied to.
const EDIT_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// The most previews that wait to be applied.
const PLANS: usize = 32;

/// How long a preview can still be applied.
const PLAN_AGE: Duration = Duration::from_secs(600);

/// Why a language request has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanguageError {
  /// The file cannot be read as text in this folder.
  Unreadable(BrowseError),
  /// The file is longer than a phone is sent, so positions in it cannot be trusted.
  TooLarge,
  /// The file changed since the phone read it.
  Stale,
  /// No server serves this kind of file.
  Unsupported,
  /// The server for this language is switched off.
  Disabled,
  /// No server program was found for the file.
  NoServer,
  /// The server did not start or stopped.
  Stopped,
  /// The server did not answer in time.
  Silent,
  /// The phone gave up waiting.
  Canceled,
  /// The server has nothing to rename there.
  NoRename,
  /// The edit touches too much to be reviewed on a phone.
  TooMuch,
  /// The preview was used already or is too old.
  Expired,
  /// A sentence of the server or of the edit that could not be made.
  Failed(String),
}

/// The folder a request works in, as the application approved it.
#[derive(Clone, Debug)]
pub struct LanguageContext {
  /// The canonical folder of a trusted project. Nothing outside it is read or changed.
  pub folder: PathBuf,
  pub settings: ServerSettings,
}

/// What a waiting preview would change, for the application to check before it is applied.
#[derive(Clone, Debug)]
pub struct PlanInfo {
  pub folder: PathBuf,
  pub files: Vec<PathBuf>,
}

/// The problems a server reported per file, with the version of the document they belong to.
type Reports = Arc<Mutex<HashMap<PathBuf, (i64, Vec<Problem>)>>>;

/// One running server.
struct Running {
  server: Server,
  session: Arc<Session>,
  reports: Reports,
  /// The files the server was told about, the latest last.
  open: Vec<PathBuf>,
  used: Instant,
}

/// A previewed edit that the phone may apply once.
struct Plan {
  id: String,
  folder: PathBuf,
  family: &'static str,
  previews: Vec<Preview>,
  made: Instant,
}

/// The servers and previews, under one lock that is never held while a server is waited for.
#[derive(Default)]
struct State {
  servers: HashMap<ServerKey, Running>,
  plans: Vec<Plan>,
  made: u64,
}

/// The file a request is about, with the server that serves it.
struct Document {
  path: PathBuf,
  text: String,
  session: Arc<Session>,
  reports: Reports,
  family: &'static str,
  deadline: Instant,
}

/// The language servers paired phones work with.
pub struct Languages {
  state: Arc<Mutex<State>>,
}

impl Default for Languages {
  /// No server runs before a phone asks.
  fn default() -> Self {
    Self::new()
  }
}

// Answering requests.
impl Languages {
  /// An empty service whose idle servers are stopped in the background until it is dropped.
  pub fn new() -> Self {
    let state = Arc::new(Mutex::new(State::default()));
    let weak: Weak<Mutex<State>> = Arc::downgrade(&state);
    // Without the thread the servers are still bounded in number and end with this value.
    let _ = thread::Builder::new().name("remote-language-idle".into()).spawn(move || loop {
      thread::sleep(IDLE_CHECK);
      let Some(state) = weak.upgrade() else { break };
      locked(&state).servers.retain(|_, running| running.used.elapsed() < IDLE);
    });
    Self { state }
  }

  /// Answers one request about the file `relative`, which the phone read as `version`.
  pub fn ask(
    &self,
    context: &LanguageContext,
    relative: &str,
    version: &str,
    action: &LanguageAction,
    cancel: &Cancel,
  ) -> Result<Value, LanguageError> {
    let document = self.document(context, relative, version, cancel)?;
    let mut answer = match action {
      LanguageAction::Diagnostics => self.diagnostics(&document, cancel)?,
      LanguageAction::Completion { line, column } => {
        let mut params = position(&document.path, *line, *column);
        params["context"] = json!({ "triggerKind": 1 });
        completions(&wait(&document, "textDocument/completion", params, cancel)?)
      }
      LanguageAction::Hover { line, column } => {
        let reply = wait(&document, "textDocument/hover", position(&document.path, *line, *column), cancel)?;
        json!({ "text": cut(&hover_text(&reply["contents"]), HOVER_LIMIT) })
      }
      LanguageAction::Symbols { query } => {
        let reply = wait(&document, "workspace/symbol", json!({ "query": query }), cancel)?;
        symbols(&context.folder, &reply)
      }
      LanguageAction::Definition { line, column } => {
        let reply = wait(&document, "textDocument/definition", position(&document.path, *line, *column), cancel)?;
        places(&context.folder, &reply)
      }
      LanguageAction::References { line, column } => {
        let mut params = position(&document.path, *line, *column);
        params["context"] = json!({ "includeDeclaration": true });
        places(&context.folder, &wait(&document, "textDocument/references", params, cancel)?)
      }
      LanguageAction::Rename { line, column, name } => {
        let mut params = position(&document.path, *line, *column);
        params["newName"] = json!(name);
        let reply = wait(&document, "textDocument/rename", params, cancel)?;
        if reply.is_null() {
          return Err(LanguageError::NoRename);
        }
        // The answer is only previewed if the file is still the one the question was about.
        unchanged(&document)?;
        self.plan(context, document.family, &reply)?.ok_or(LanguageError::NoRename)?
      }
      LanguageAction::Format => self.format(context, &document, cancel)?,
      LanguageAction::Outline => {
        let params = json!({ "textDocument": { "uri": ws_language::file_uri(&document.path) } });
        outline(&wait(&document, "textDocument/documentSymbol", params, cancel)?)
      }
      LanguageAction::Fixes { line, column } => self.fixes(context, &document, *line, *column, cancel)?,
    };
    // An answer about text that changed while the server worked would point at the wrong places.
    unchanged(&document)?;
    answer["version"] = json!(version);
    Ok(answer)
  }

  /// What applying a preview would change; nothing when it is used up or too old.
  pub fn planned(&self, id: &str) -> Option<PlanInfo> {
    let state = locked(&self.state);
    let plan = state.plans.iter().find(|plan| plan.id == id && plan.made.elapsed() < PLAN_AGE)?;
    Some(PlanInfo { folder: plan.folder.clone(), files: plan.previews.iter().map(|preview| preview.path.clone()).collect() })
  }

  /// Writes a previewed edit, all files or none. It is refused when any file changed since the preview. A preview is used once.
  pub fn apply(&self, id: &str, settings: &ServerSettings) -> Result<Value, LanguageError> {
    // Held throughout, so that two phones cannot interleave their writes.
    let mut state = locked(&self.state);
    let at = state.plans.iter().position(|plan| plan.id == id).ok_or(LanguageError::Expired)?;
    let plan = state.plans.remove(at);
    if plan.made.elapsed() >= PLAN_AGE {
      return Err(LanguageError::Expired);
    }
    if settings.disabled.contains(plan.family) {
      return Err(LanguageError::Disabled);
    }
    // A file replaced by a link since the preview would be written somewhere else.
    for preview in &plan.previews {
      if !preview.path.canonicalize().is_ok_and(|now| now == preview.path) {
        return Err(LanguageError::Stale);
      }
    }
    if ws_language::stale_file(&plan.previews, |path| std::fs::read_to_string(path).ok()).is_some() {
      return Err(LanguageError::Stale);
    }
    let previews: Vec<&Preview> = plan.previews.iter().collect();
    ws_language::write_files(&previews, &StdDisk).map_err(LanguageError::Failed)?;
    Ok(json!({ "files": previews.len() }))
  }

  /// Stops every server and forgets every preview below `folder`, as taking its trust back requires.
  pub fn stop_under(&self, folder: &Path) {
    let mut state = locked(&self.state);
    state.servers.retain(|(root, _), _| !root.starts_with(folder));
    state.plans.retain(|plan| !plan.folder.starts_with(folder));
  }

  /// The servers that run now.
  pub fn running(&self) -> usize {
    locked(&self.state).servers.values().filter(|running| running.session.is_running()).count()
  }

  /// Reads the file, checks that the phone saw the same text, and has the server told about it and every other open file.
  fn document(&self, context: &LanguageContext, relative: &str, version: &str, cancel: &Cancel) -> Result<Document, LanguageError> {
    let deadline = Instant::now() + PATIENCE;
    let source = browse::source(&context.folder, relative).map_err(LanguageError::Unreadable)?;
    let (path, text) = source.ok_or(LanguageError::TooLarge)?;
    let language = ws_language::language_id(&path).ok_or(LanguageError::Unsupported)?;
    let mut state = locked(&self.state);
    // A server switched off on the computer stops here too.
    state.servers.retain(|(_, family), running| !context.settings.disabled.contains(*family) && running.session.is_running());
    if context.settings.disabled.contains(ws_language::family_of(language)) {
      return Err(LanguageError::Disabled);
    }
    if browse::content_version(text.as_bytes()) != version {
      return Err(LanguageError::Stale);
    }
    let server = ws_language::find_server_with(&path, Some(&context.folder), &context.settings).ok_or(LanguageError::NoServer)?;
    let key = server.key();
    // Another program was chosen for the language since this one started.
    if state.servers.get(&key).is_some_and(|running| running.server != server) {
      state.servers.remove(&key);
    }
    if !state.servers.contains_key(&key) {
      if state.servers.len() >= SERVERS {
        let oldest = state.servers.iter().min_by_key(|(_, running)| running.used).map(|(key, _)| key.clone());
        oldest.and_then(|key| state.servers.remove(&key));
      }
      state.servers.insert(key.clone(), start(server)?);
    }
    let running = state.servers.get_mut(&key).ok_or(LanguageError::Stopped)?;
    running.used = Instant::now();
    running.open.retain(|open| open != &path);
    // The other files may have changed on disk since the server heard of them.
    running.open.retain(|open| match std::fs::read_to_string(open) {
      Ok(text) => {
        running.session.sync(open, &text);
        true
      }
      Err(_) => {
        running.session.close(open);
        false
      }
    });
    while running.open.len() >= DOCUMENTS {
      running.session.close(&running.open.remove(0));
    }
    running.session.sync(&path, &text);
    running.open.push(path.clone());
    let document = Document { path, text, session: running.session.clone(), reports: running.reports.clone(), family: key.1, deadline };
    drop(state);
    // Requests are only taken once the server has answered its initialization.
    while !document.session.started() {
      if cancel.is_set() {
        return Err(LanguageError::Canceled);
      }
      if !document.session.is_running() || Instant::now() >= document.deadline {
        return Err(LanguageError::Stopped);
      }
      thread::sleep(POLL);
    }
    Ok(document)
  }

  /// The problems reported for exactly this text. A report for an earlier version never counts.
  fn diagnostics(&self, document: &Document, cancel: &Cancel) -> Result<Value, LanguageError> {
    let problems = report(document, cancel)?;
    let reported = problems.is_some();
    let listed: Vec<Value> = problems
      .unwrap_or_default()
      .into_iter()
      .take(LIST_LIMIT)
      .map(|problem| {
        json!({
          "line": problem.line, "column": problem.column, "endLine": problem.end_line, "endColumn": problem.end_column,
          "severity": severity(problem.severity), "message": cut(&problem.message, 1_000), "source": problem.source,
        })
      })
      .collect();
    Ok(json!({ "reported": reported, "problems": listed }))
  }

  /// The fixes that change files and nothing else, each with its preview.
  fn fixes(&self, context: &LanguageContext, document: &Document, line: u32, column: u32, cancel: &Cancel) -> Result<Value, LanguageError> {
    let problems: Vec<Problem> =
      report(document, cancel)?.unwrap_or_default().into_iter().filter(|problem| problem.line <= line && line <= problem.end_line).collect();
    let start = problems.first().map_or((line, column), |problem| (problem.line, problem.column));
    let end = problems.iter().map(|problem| (problem.end_line, problem.end_column)).max().unwrap_or((line, column));
    let diagnostics: Vec<Value> = problems
      .iter()
      .map(|problem| {
        let code = problem.code.as_ref().map(|code| code.parse::<i64>().map_or_else(|_| json!(code), |code| json!(code)));
        json!({
          "range": range((problem.line, problem.column), (problem.end_line, problem.end_column)),
          "code": code, "message": problem.message, "source": problem.source,
          "severity": severity_number(problem.severity),
        })
      })
      .collect();
    let params = json!({
      "textDocument": { "uri": ws_language::file_uri(&document.path) },
      "range": range(start, end),
      "context": { "diagnostics": diagnostics },
    });
    let reply = wait(document, "textDocument/codeAction", params, cancel)?;
    unchanged(document)?;
    let mut fixes = Vec::new();
    for action in reply.as_array().into_iter().flatten() {
      // A command runs code in the server, which a preview cannot show, so only plain edits are offered.
      if fixes.len() >= FIX_LIMIT || !action["command"].is_null() || !action["disabled"].is_null() || !action["edit"].is_object() {
        continue;
      }
      let Some(title) = action["title"].as_str() else { continue };
      // One fix that cannot be shown leaves the others.
      if let Ok(Some(mut plan)) = self.plan(context, document.family, &action["edit"]) {
        plan["title"] = json!(title);
        fixes.push(plan);
      }
    }
    Ok(json!({ "fixes": fixes }))
  }

  /// A preview of the server's formatting, offered the way a fix is so that the phone applies both alike.
  fn format(&self, context: &LanguageContext, document: &Document, cancel: &Cancel) -> Result<Value, LanguageError> {
    let uri = ws_language::file_uri(&document.path);
    let params = json!({ "textDocument": { "uri": &uri }, "options": { "tabSize": 2, "insertSpaces": true } });
    let reply = wait(document, "textDocument/formatting", params, cancel)?;
    unchanged(document)?;
    let mut fixes = Vec::new();
    if reply.as_array().is_some_and(|edits| !edits.is_empty()) {
      let mut changes = serde_json::Map::new();
      changes.insert(uri, reply);
      if let Some(mut plan) = self.plan(context, document.family, &json!({ "changes": changes }))? {
        plan["title"] = json!("Format document");
        fixes.push(plan);
      }
    }
    Ok(json!({ "fixes": fixes }))
  }

  /// Keeps a workspace edit to be applied later and says what it would change; nothing when it changes nothing.
  fn plan(&self, context: &LanguageContext, family: &'static str, edit: &Value) -> Result<Option<Value>, LanguageError> {
    let mut files = ws_language::parse_workspace_edit(edit, &context.folder).map_err(LanguageError::Failed)?;
    if files.is_empty() {
      return Ok(None);
    }
    if files.len() > EDIT_FILES {
      return Err(LanguageError::TooMuch);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for file in &mut files {
      file.path = inside(&context.folder, &file.path)?;
    }
    let previews = ws_language::preview(&files, |path| {
      std::fs::metadata(path).ok().filter(|metadata| metadata.len() <= EDIT_FILE_BYTES).and_then(|_| std::fs::read_to_string(path).ok())
    })
    .map_err(LanguageError::Failed)?;
    let mut size = 0;
    let mut shown = Vec::with_capacity(files.len());
    for (file, preview) in files.iter().zip(&previews) {
      let hunks = hunks(&preview.before, file)?;
      size += hunks.iter().map(|hunk| hunk["before"].as_str().map_or(0, str::len) + hunk["after"].as_str().map_or(0, str::len)).sum::<usize>();
      // What cannot be read in full is not offered, so that nothing is agreed to unseen.
      if size > EDIT_TEXT {
        return Err(LanguageError::TooMuch);
      }
      shown.push(json!({ "path": relative(&context.folder, &preview.path), "edits": preview.count, "hunks": hunks }));
    }
    let mut state = locked(&self.state);
    state.made += 1;
    let id = fingerprint(&format!("{}:{:?}:{:?}", state.made, Instant::now(), context.folder));
    state.plans.retain(|plan| plan.made.elapsed() < PLAN_AGE);
    if state.plans.len() >= PLANS {
      state.plans.remove(0);
    }
    state.plans.push(Plan { id: id.clone(), folder: context.folder.clone(), family, previews, made: Instant::now() });
    Ok(Some(json!({ "plan": id, "files": shown })))
  }
}

/// The state, also after a panic elsewhere left the lock marked.
fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
  state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a server and takes in what it reports on a thread of its own, which ends with the server.
fn start(server: Server) -> Result<Running, LanguageError> {
  let (session, mut updates) = Session::start(&server).map_err(|error| LanguageError::Failed(error.to_string()))?;
  let reports = Reports::default();
  let kept = reports.clone();
  thread::Builder::new()
    .name("remote-language-reports".into())
    .spawn(move || {
      // The updates must be read for as long as the server runs: an unread queue ends the session.
      while let Some(update) = futures::executor::block_on(updates.next()) {
        if let UpdateKind::Problems(problems) = update.kind {
          kept.lock().unwrap_or_else(PoisonError::into_inner).insert(update.path, (update.version, problems));
        }
      }
    })
    .map_err(|error| LanguageError::Failed(error.to_string()))?;
  Ok(Running { server, session: Arc::new(session), reports, open: Vec::new(), used: Instant::now() })
}

/// Waits for the report on the document's text; nothing when the server has not made one in time.
fn report(document: &Document, cancel: &Cancel) -> Result<Option<Vec<Problem>>, LanguageError> {
  let until = document.deadline.min(Instant::now() + REPORT_PATIENCE);
  loop {
    let found = document.reports.lock().unwrap_or_else(PoisonError::into_inner).get(&document.path).cloned();
    if let Some((version, problems)) = found {
      if document.session.matches_document(&document.path, version, &document.text) {
        return Ok(Some(problems));
      }
    }
    if cancel.is_set() {
      return Err(LanguageError::Canceled);
    }
    if !document.session.is_running() {
      return Err(LanguageError::Stopped);
    }
    if Instant::now() >= until {
      return Ok(None);
    }
    thread::sleep(POLL);
  }
}

/// Sends a request and waits for its answer. Giving up drops the receiver, which has the session tell the server to stop.
fn wait(document: &Document, method: &str, params: Value, cancel: &Cancel) -> Result<Value, LanguageError> {
  let mut answer: oneshot::Receiver<Result<Value, String>> = document.session.request(method, params);
  loop {
    match answer.try_recv() {
      Ok(Some(reply)) => return reply.map_err(LanguageError::Failed),
      Ok(None) => {}
      Err(oneshot::Canceled) => return Err(LanguageError::Silent),
    }
    if cancel.is_set() {
      return Err(LanguageError::Canceled);
    }
    if Instant::now() >= document.deadline {
      return Err(LanguageError::Silent);
    }
    thread::sleep(POLL);
  }
}

/// Refuses to answer for a file that no longer has the text the question was about.
fn unchanged(document: &Document) -> Result<(), LanguageError> {
  if std::fs::read_to_string(&document.path).is_ok_and(|now| now == document.text) {
    Ok(())
  } else {
    Err(LanguageError::Stale)
  }
}

/// The real place of a file an edit names, which has to stay in the folder and out of Git's own data.
fn inside(folder: &Path, path: &Path) -> Result<PathBuf, LanguageError> {
  let outside = || LanguageError::Failed(format!("The language server asked to change a file outside the project: {}", path.display()));
  let real = path.canonicalize().map_err(|_| outside())?;
  let below = real.strip_prefix(folder).map_err(|_| outside())?;
  if below.components().any(|part| matches!(part, Component::Normal(name) if name == ".git")) {
    return Err(outside());
  }
  Ok(real)
}

/// The changed stretches of one file: the lines edits touch, before and after. Edits that share a line share a stretch.
fn hunks(before: &str, file: &FileEdits) -> Result<Vec<Value>, LanguageError> {
  let lines: Vec<&str> = before.split_inclusive('\n').collect();
  let mut edits = file.edits.clone();
  edits.sort_by_key(|edit| (edit.range.start.line, edit.range.start.character));
  let mut hunks = Vec::new();
  let mut from = 0;
  while from < edits.len() {
    let first = edits[from].range.start.line;
    let mut last = edits[from].range.end.line;
    let mut to = from + 1;
    while to < edits.len() && edits[to].range.start.line <= last {
      last = last.max(edits[to].range.end.line);
      to += 1;
    }
    let slice = lines[(first as usize).min(lines.len())..(last as usize + 1).min(lines.len())].concat();
    let mut shifted = edits[from..to].to_vec();
    for edit in &mut shifted {
      edit.range.start.line -= first;
      edit.range.end.line -= first;
    }
    let after = ws_language::apply_text_edits(&slice, &shifted).map_err(LanguageError::Failed)?;
    hunks.push(json!({ "line": first + 1, "before": slice.trim_end_matches(['\r', '\n']), "after": after.trim_end_matches(['\r', '\n']) }));
    from = to;
  }
  Ok(hunks)
}

/// A request's document and place in it. Lines and columns start at 0 and columns count UTF-16 units, as on the computer.
fn position(path: &Path, line: u32, column: u32) -> Value {
  json!({ "textDocument": { "uri": ws_language::file_uri(path) }, "position": { "line": line, "character": column } })
}

/// A protocol range from two places.
fn range(start: (u32, u32), end: (u32, u32)) -> Value {
  json!({ "start": { "line": start.0, "character": start.1 }, "end": { "line": end.0, "character": end.1 } })
}

/// The number the protocol gives a severity.
fn severity_number(severity: ws_language::Severity) -> u8 {
  match severity {
    ws_language::Severity::Error => 1,
    ws_language::Severity::Warning => 2,
    ws_language::Severity::Info => 3,
    ws_language::Severity::Hint => 4,
  }
}

/// The name a phone knows a severity by.
fn severity(severity: ws_language::Severity) -> &'static str {
  match severity {
    ws_language::Severity::Error => "error",
    ws_language::Severity::Warning => "warning",
    ws_language::Severity::Info => "info",
    ws_language::Severity::Hint => "hint",
  }
}

/// A text of at most `limit` characters.
fn cut(text: &str, limit: usize) -> String {
  match text.char_indices().nth(limit) {
    Some((end, _)) => format!("{}…", &text[..end]),
    None => text.to_string(),
  }
}

/// The names a server suggests, with what it says about each.
fn completions(reply: &Value) -> Value {
  let items = reply.as_array().or_else(|| reply["items"].as_array());
  let listed: Vec<Value> = items
    .into_iter()
    .flatten()
    .filter_map(|item| Some(json!({ "label": item["label"].as_str()?, "detail": item["detail"].as_str().map(|detail| cut(detail, 200)) })))
    .take(LIST_LIMIT)
    .collect();
  json!({ "items": listed })
}

/// The text of a hover answer in any of the protocol's shapes.
fn hover_text(contents: &Value) -> String {
  match contents {
    Value::String(text) => text.clone(),
    Value::Array(parts) => parts.iter().map(hover_text).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n"),
    part => part["value"].as_str().unwrap_or_default().to_string(),
  }
}

/// A path as the phone names files: below the folder, with forward slashes.
fn relative(folder: &Path, path: &Path) -> Option<String> {
  let below = path.strip_prefix(folder).ok()?;
  Some(below.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

/// Declarations found by name.
fn symbols(folder: &Path, reply: &Value) -> Value {
  let listed: Vec<Value> = ws_language::parse_workspace_symbols(reply, folder)
    .into_iter()
    .take(LIST_LIMIT)
    .filter_map(|symbol| {
      Some(json!({
        "name": symbol.name, "container": symbol.container, "path": relative(folder, &symbol.path)?,
        "line": symbol.line, "column": symbol.column,
      }))
    })
    .collect();
  json!({ "symbols": listed })
}

/// Definitions or references. Those outside the folder, as in a toolchain's sources, are only counted.
fn places(folder: &Path, reply: &Value) -> Value {
  let mut outside = 0;
  let mut files: HashMap<PathBuf, Option<String>> = HashMap::new();
  let mut listed = Vec::new();
  for location in ws_language::parse_locations(reply) {
    let Some(path) = inside(folder, &location.path).ok().and_then(|real| relative(folder, &real)) else {
      outside += 1;
      continue;
    };
    if listed.len() >= LIST_LIMIT {
      break;
    }
    let text = files.entry(location.path.clone()).or_insert_with(|| std::fs::read_to_string(&location.path).ok());
    let line = text.as_ref().and_then(|text| text.lines().nth(location.line as usize)).map(|line| cut(line.trim(), 200));
    listed.push(json!({ "path": path, "line": location.line, "column": location.column, "text": line }));
  }
  json!({ "places": listed, "outside": outside })
}

/// The declarations a server listed, nested ones after their parent with a greater depth. Both shapes of the answer are read.
fn outline(reply: &Value) -> Value {
  let mut found = Vec::new();
  let mut waiting: Vec<(&Value, usize)> = reply.as_array().into_iter().flatten().rev().map(|symbol| (symbol, 0)).collect();
  while let Some((symbol, depth)) = waiting.pop() {
    if found.len() >= LIST_LIMIT * 5 {
      break;
    }
    // A tree names its range itself; the flat shape has it inside a location.
    let range = if symbol["selectionRange"].is_object() { &symbol["selectionRange"] } else { &symbol["location"]["range"] };
    if let (Some(name), Some(line)) = (symbol["name"].as_str(), range["start"]["line"].as_u64()) {
      found.push(json!({ "name": name, "line": line, "depth": depth }));
    }
    waiting.extend(symbol["children"].as_array().into_iter().flatten().rev().map(|child| (child, depth + 1)));
  }
  json!({ "symbols": found })
}
