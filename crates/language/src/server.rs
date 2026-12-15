//! Owns TypeScript language-server discovery, JSON-RPC sessions, and the lifecycle of open documents.

use crate::{
  file_path, file_uri,
  semantic::{Legend, TOKEN_MODIFIERS, TOKEN_TYPES},
  Location, Problem, SemanticToken, Severity,
};
use futures::channel::{
  mpsc::{channel, Receiver, Sender},
  oneshot,
};
use serde_json::{json, Value};
use std::{
  collections::HashMap,
  io::{self, BufRead, BufReader, Read, Write},
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  sync::{mpsc, Arc, Mutex},
  time::{Duration, Instant},
};

/// A language server result tied to an exact document version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
  pub path: PathBuf,
  pub version: i64,
  pub kind: UpdateKind,
}

/// Independent overlays that can be refreshed without changing one another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateKind {
  Problems(Vec<Problem>),
  Semantic(Vec<SemanticToken>),
}

/// How to start a language server: a program, its arguments and the project folder it serves. Files that share a root
/// share one server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
  pub program: PathBuf,
  pub args: Vec<String>,
  pub root: PathBuf,
  /// Which language family the server speaks (`typescript`, `rust`, `python`). Two servers of different families can share a root.
  pub family: &'static str,
}

/// What tells the servers of one project apart: where they work and which language they speak.
pub type ServerKey = (PathBuf, &'static str);

impl Server {
  /// The key under which the server's session is kept.
  pub fn key(&self) -> ServerKey {
    (self.root.clone(), self.family)
  }
}

/// The language the protocol calls a file, or `None` for files no server here handles (JavaScript, TypeScript, Rust and Python).
pub fn language_id(path: &Path) -> Option<&'static str> {
  match path.extension()?.to_str()? {
    "ts" | "mts" | "cts" => Some("typescript"),
    "tsx" => Some("typescriptreact"),
    "js" | "mjs" | "cjs" => Some("javascript"),
    "jsx" => Some("javascriptreact"),
    "rs" => Some("rust"),
    "py" | "pyi" => Some("python"),
    _ => None,
  }
}

/// Selects a project server, the bundled server, or an installed server on PATH. Discovery requires
/// the canonical workspace root approved by the user and a file inside it.
pub fn find_server(file: &Path, trusted_root: Option<&Path>) -> Option<Server> {
  let language = language_id(file)?;
  let root = trusted_root?;
  let file = file.canonicalize().ok()?;
  let parent = file.parent().filter(|parent| parent.starts_with(root))?;
  match language {
    "rust" => return find_rust_server(parent, root),
    "python" => return find_python_server(parent, root),
    _ => {}
  }
  let mut ancestors = parent.ancestors().take_while(|folder| folder.starts_with(root));
  let platform = format!(
    "typescript-{}-{}",
    match std::env::consts::OS {
      "macos" => "darwin",
      "windows" => "win32",
      other => other,
    },
    match std::env::consts::ARCH {
      "aarch64" => "arm64",
      "x86_64" => "x64",
      other => other,
    }
  );
  let executable = |name: &str| if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
  for folder in ancestors.clone() {
    let native = folder.join("node_modules/@typescript").join(&platform).join("lib").join(executable("tsc"));
    if native.is_file() {
      return Some(Server { program: native, args: vec!["--lsp".into(), "--stdio".into()], root: folder.to_path_buf(), family: "typescript" });
    }
    let local = folder.join("node_modules/.bin").join(if cfg!(windows) { "typescript-language-server.cmd" } else { "typescript-language-server" });
    if local.is_file() {
      return Some(Server { program: local, args: vec!["--stdio".into()], root: folder.to_path_buf(), family: "typescript" });
    }
  }
  let fallback_root = ancestors
    .find(|folder| ["tsconfig.json", "jsconfig.json", "package.json", ".git"].iter().any(|marker| folder.join(marker).exists()))
    .unwrap_or(parent);
  // A packaged editor can start TypeScript without requiring Node or a separate server installation.
  #[cfg(target_os = "macos")]
  if let Some(program) = bundled_typescript() {
    return Some(Server { program, args: vec!["--lsp".into(), "--stdio".into()], root: fallback_root.to_path_buf(), family: "typescript" });
  }
  let mut folders: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
  folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
  folders
    .into_iter()
    .filter(|folder| folder.is_absolute())
    // Package managers install it as a `.cmd` launcher on Windows.
    .map(|folder| folder.join(if cfg!(windows) { "typescript-language-server.cmd" } else { "typescript-language-server" }))
    .find(|candidate| candidate.is_file())
    .map(|program| Server { program, args: vec!["--stdio".into()], root: fallback_root.to_path_buf(), family: "typescript" })
}

/// The folders programs are looked for in: `PATH`, then the places toolchains install to that a desktop launch may not have on it.
fn tool_folders() -> Vec<PathBuf> {
  let mut folders: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
  if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
    folders.push(std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from).join("bin"));
    folders.push(home.join(".local/bin"));
  }
  folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
  folders.into_iter().filter(|folder| folder.is_absolute()).collect()
}

/// The first of `names` found in the folders, as an executable file.
fn find_tool(folders: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
  let suffix = if cfg!(windows) { ".exe" } else { "" };
  folders.iter().flat_map(|folder| names.iter().map(move |name| folder.join(format!("{name}{suffix}")))).find(|candidate| candidate.is_file())
}

/// rust-analyzer for a Rust file: the outermost Cargo project inside the trusted root is the workspace.
fn find_rust_server(parent: &Path, trusted_root: &Path) -> Option<Server> {
  let workspace =
    parent.ancestors().take_while(|folder| folder.starts_with(trusted_root)).filter(|folder| folder.join("Cargo.toml").is_file()).last()?;
  let program = find_tool(&tool_folders(), &["rust-analyzer"])?;
  Some(Server { program, args: Vec::new(), root: workspace.to_path_buf(), family: "rust" })
}

/// A Python server: the project's own environment first, then one installed for the user.
fn find_python_server(parent: &Path, trusted_root: &Path) -> Option<Server> {
  let ancestors: Vec<&Path> = parent.ancestors().take_while(|folder| folder.starts_with(trusted_root)).collect();
  let root = ancestors
    .iter()
    .find(|folder| ["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt", ".git"].iter().any(|marker| folder.join(marker).exists()))
    .copied()
    .unwrap_or(parent);
  let environment = if cfg!(windows) { "Scripts" } else { "bin" };
  let mut folders: Vec<PathBuf> =
    ancestors.iter().flat_map(|folder| [folder.join(".venv").join(environment), folder.join("venv").join(environment)]).collect();
  folders.extend(tool_folders());
  // The servers are tried in this order; each is started the way its own documentation says.
  for (name, args) in [("pyright-langserver", vec!["--stdio"]), ("basedpyright-langserver", vec!["--stdio"]), ("pylsp", Vec::new())] {
    if let Some(program) = find_tool(&folders, &[name]) {
      return Some(Server { program, args: args.into_iter().map(String::from).collect(), root: root.to_path_buf(), family: "python" });
    }
  }
  None
}

/// How restarts of a server that keeps stopping are spaced out and when they end.
#[derive(Clone, Debug, Default)]
pub struct Backoff {
  failures: Vec<Instant>,
}

/// A server that stayed up this long starts over with a fresh allowance.
pub const BACKOFF_WINDOW: Duration = Duration::from_secs(300);

/// Restarts allowed within [`BACKOFF_WINDOW`].
pub const MAX_RESTARTS: usize = 5;

impl Backoff {
  /// Records a stop at `now` and says how long to wait before starting the server again, or `None` when it has stopped too often.
  /// The waits double from three quarters of a second up to thirty seconds.
  pub fn next(&mut self, now: Instant) -> Option<Duration> {
    self.failures.retain(|failure| now.saturating_duration_since(*failure) < BACKOFF_WINDOW);
    self.failures.push(now);
    if self.failures.len() > MAX_RESTARTS {
      return None;
    }
    let doublings = (self.failures.len() - 1) as u32;
    Some((Duration::from_millis(750) * 2u32.pow(doublings)).min(Duration::from_secs(30)))
  }
}

/// Locate the signed compiler and language server in the running macOS application's resources.
#[cfg(target_os = "macos")]
fn bundled_typescript() -> Option<PathBuf> {
  let executable = std::env::current_exe().ok()?;
  let contents = executable.parent()?.parent()?;
  if executable.parent()?.file_name()? != "MacOS" || contents.file_name()? != "Contents" {
    return None;
  }
  let program = contents.join("Resources/TypeScript/lib/tsc");
  program.is_file().then_some(program)
}

const MAX_HEADER: u64 = 8 * 1024;
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_QUEUED: usize = 128;
const MAX_PENDING: usize = 64;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(12);

/// Keeps the latest text, language, and version reported for an open file.
struct Document {
  version: i64,
  text: String,
}

/// Records the response expected for an outstanding JSON-RPC request.
enum Reply {
  Request(oneshot::Sender<Result<Value, String>>),
  Diagnostic(PathBuf, i64),
  Semantic(PathBuf, i64),
}

/// Associates an outstanding request with its reply handler and timeout.
struct Pending {
  deadline: Instant,
  reply: Reply,
}

/// Tracks initialization, open documents, capabilities, and outstanding work under the session lock.
#[derive(Default)]
struct State {
  ready: bool,
  stopped: bool,
  supports_pull_diagnostics: bool,
  /// The semantic-token indices advertised by the current server.
  semantic_legend: Option<Legend>,
  incremental_sync: bool,
  formatting: bool,
  /// Whether the server advertises formatting a selected range.
  range_formatting: bool,
  documents: HashMap<PathBuf, Document>,
  pending: HashMap<i64, Pending>,
  next_id: i64,
}

impl State {
  /// Mark the session stopped and release callers waiting for outstanding responses.
  fn stop(&mut self) {
    self.stopped = true;
    self.pending.clear();
    self.documents.clear();
  }

  /// Allocate and track a request only while the session can send it.
  fn request_id(&mut self, reply: Reply) -> Option<i64> {
    if self.stopped || self.pending.len() >= MAX_PENDING {
      return None;
    }
    self.next_id += 1;
    self.pending.insert(self.next_id, Pending { deadline: Instant::now() + REQUEST_TIMEOUT, reply });
    Some(self.next_id)
  }
}

/// Shares the child transport and synchronized session state between worker threads.
struct Shared {
  outgoing: mpsc::SyncSender<Value>,
  state: Mutex<State>,
}

impl Shared {
  /// Stop both the transport and the state that accepts requests.
  fn stop(&self) {
    if let Ok(mut state) = self.state.lock() {
      state.stop();
    }
  }

  /// Write a framed JSON-RPC message and stop the session if the transport fails.
  fn write(&self, state: &mut State, message: Value) {
    if !state.stopped && self.outgoing.try_send(message).is_err() {
      state.stop();
    }
  }

  /// Request diagnostics against the version of the document known to the server.
  fn diagnostics(&self, state: &mut State, path: &Path, version: i64) {
    if !state.supports_pull_diagnostics {
      return;
    }
    state.pending.retain(|_, pending| !matches!(&pending.reply, Reply::Diagnostic(other, _) if other == path));
    if let Some(id) = state.request_id(Reply::Diagnostic(path.to_path_buf(), version)) {
      self.write(
        state,
        json!({
          "jsonrpc": "2.0", "id": id, "method": "textDocument/diagnostic",
          "params": { "textDocument": { "uri": file_uri(path) } },
        }),
      );
    }
  }
  /// Request the current symbol roles after opening or changing a document.
  fn semantic_tokens(&self, state: &mut State, path: &Path, version: i64) {
    if state.semantic_legend.is_none() {
      return;
    }
    // A response for an earlier document version cannot update its colors.
    state.pending.retain(|_, pending| !matches!(&pending.reply, Reply::Semantic(other, _) if other == path));
    if let Some(id) = state.request_id(Reply::Semantic(path.to_path_buf(), version)) {
      self.write(
        state,
        json!({
          "jsonrpc": "2.0", "id": id, "method": "textDocument/semanticTokens/full",
          "params": { "textDocument": { "uri": file_uri(path) } },
        }),
      );
    }
  }
}

/// A running language server for one project.
pub struct Session {
  shared: Arc<Shared>,
  child: Arc<Mutex<Option<Child>>>,
}

impl Session {
  /// Diagnostics and semantic tokens arrive until the server exits or the connection is closed.
  pub fn start(server: &Server) -> io::Result<(Session, Receiver<Update>)> {
    let mut child = Command::new(&server.program)
      .args(&server.args)
      .current_dir(&server.root)
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()?;
    let missing = || io::Error::new(io::ErrorKind::BrokenPipe, "the language server has no pipes");
    let mut stdin = child.stdin.take().ok_or_else(missing)?;
    let stdout = child.stdout.take().ok_or_else(missing)?;
    let (outgoing, messages) = mpsc::sync_channel(MAX_QUEUED + 1);
    let shared = Arc::new(Shared { outgoing, state: Mutex::new(State::default()) });
    let child = Arc::new(Mutex::new(Some(child)));
    let session = Session { shared: shared.clone(), child: child.clone() };
    let monitor = shared.clone();
    let (mut sender, receiver) = channel(MAX_PENDING);
    let mut watchdog_updates = sender.clone();
    std::thread::Builder::new().name("lsp-watchdog".into()).spawn(move || {
      let started = Instant::now();
      loop {
        {
          let Ok(mut state) = monitor.state.lock() else { break };
          if !state.ready && started.elapsed() >= INITIALIZE_TIMEOUT {
            state.stop();
          }
          let now = Instant::now();
          state.pending.retain(|_, request| request.deadline > now && !matches!(&request.reply, Reply::Request(sender) if sender.is_canceled()));
          if state.stopped {
            break;
          }
        }
        if child.lock().is_ok_and(|mut child| child.as_mut().is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_some()))) {
          monitor.stop();
          break;
        }
        std::thread::sleep(Duration::from_millis(50));
      }
      watchdog_updates.close_channel();
      let process = child.lock().ok().and_then(|mut child| child.take());
      if let Some(mut process) = process {
        let _ = process.kill();
        let _ = process.wait();
      }
    })?;
    let writer = Arc::downgrade(&shared);
    std::thread::Builder::new().name("lsp-writer".into()).spawn(move || {
      for message in messages {
        let body = message.to_string();
        if write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| stdin.flush()).is_err() {
          if let Some(shared) = writer.upgrade() {
            shared.stop();
          }
          break;
        }
      }
    })?;
    let initialized = json!({
      "jsonrpc": "2.0", "id": 0, "method": "initialize",
      "params": {
        "processId": std::process::id(),
        "rootUri": file_uri(&server.root),
        "capabilities": {
          "general": { "positionEncodings": ["utf-16"] },
          "textDocument": {
            "synchronization": { "didSave": false },
            "publishDiagnostics": { "versionSupport": true },
            "diagnostic": { "dynamicRegistration": false },
            "completion": { "completionItem": { "snippetSupport": false, "documentationFormat": ["markdown", "plaintext"] } },
            "codeAction": { "codeActionLiteralSupport": { "codeActionKind": { "valueSet": ["quickfix"] } } },
            "hover": { "contentFormat": ["markdown", "plaintext"] },
            "semanticTokens": {
              "requests": { "full": true }, "formats": ["relative"],
              "tokenTypes": TOKEN_TYPES, "tokenModifiers": TOKEN_MODIFIERS
            }
          },
          "workspace": { "configuration": true }
        },
        "workspaceFolders": [{ "uri": file_uri(&server.root), "name": "project" }]
      }
    });
    if let Ok(mut state) = shared.state.lock() {
      shared.write(&mut state, initialized);
    }
    std::thread::Builder::new().name("lsp-reader".into()).spawn(move || {
      read_messages(BufReader::new(stdout), &shared, &mut sender);
      shared.stop();
    })?;
    Ok((session, receiver))
  }

  /// Opens or updates the document before later requests for it are enqueued.
  pub fn sync(&self, path: &Path, text: &str) {
    let Some(language) = language_id(path) else { return };
    let Ok(mut state) = self.shared.state.lock() else { return };
    if state.stopped || state.documents.get(path).is_some_and(|document| document.text == text) {
      return;
    }
    let uri = file_uri(path);
    // A single monotonically increasing counter also prevents late replies after a close and reopen.
    state.next_id += 1;
    let version = state.next_id;
    let previous = state.documents.insert(path.to_path_buf(), Document { version, text: text.to_owned() });
    if !state.ready {
      return;
    }
    let message = if let Some(previous) = previous {
      let mut change = json!({ "text": text });
      if state.incremental_sync {
        let mut lines = previous.text.split('\n');
        let last = lines.next_back().unwrap_or_default().trim_end_matches('\r');
        change["range"] = json!({ "start": { "line": 0, "character": 0 },
          "end": { "line": lines.count(), "character": last.encode_utf16().count() } });
      }
      json!({
        "jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": { "textDocument": { "uri": uri, "version": version }, "contentChanges": [change] },
      })
    } else {
      open_message(path, language, version, text)
    };
    self.shared.write(&mut state, message);
    self.shared.diagnostics(&mut state, path, version);
    self.shared.semantic_tokens(&mut state, path, version);
  }

  /// Sends a request and resolves it or cancels the receiver at its deadline.
  pub fn request(&self, method: &str, params: Value) -> oneshot::Receiver<Result<Value, String>> {
    let (sender, receiver) = oneshot::channel();
    let Ok(mut state) = self.shared.state.lock() else { return receiver };
    if state.ready {
      if let Some(id) = state.request_id(Reply::Request(sender)) {
        self.shared.write(&mut state, json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
      }
    }
    receiver
  }

  /// Reject a response if the document was changed or replaced since the request.
  pub fn matches_document(&self, path: &Path, version: i64, text: &str) -> bool {
    self
      .shared
      .state
      .lock()
      .is_ok_and(|state| !state.stopped && state.documents.get(path).is_some_and(|document| document.version == version && document.text == text))
  }

  /// Expose the formatting capability reported at initialization.
  pub fn supports_formatting(&self) -> bool {
    self.shared.state.lock().is_ok_and(|state| state.ready && !state.stopped && state.formatting)
  }

  /// Expose the selection formatting capability reported at initialization.
  pub fn supports_range_formatting(&self) -> bool {
    self.shared.state.lock().is_ok_and(|state| state.ready && !state.stopped && state.range_formatting)
  }

  /// Tell callers whether the transport still accepts work.
  pub fn is_running(&self) -> bool {
    self.shared.state.lock().is_ok_and(|state| !state.stopped)
  }

  /// Stop the child and release outstanding request waiters.
  pub fn shutdown(&self) {
    self.shared.stop();
    if let Ok(mut child) = self.child.lock() {
      if let Some(child) = child.as_mut() {
        let _ = child.kill();
      }
    }
  }

  /// Drop the open document state and notify the server when appropriate.
  pub fn close(&self, path: &Path) {
    let Ok(mut state) = self.shared.state.lock() else { return };
    if state.documents.remove(path).is_some() && state.ready {
      self.shared.write(
        &mut state,
        json!({
          "jsonrpc": "2.0", "method": "textDocument/didClose",
          "params": { "textDocument": { "uri": file_uri(path) } },
        }),
      );
    }
  }
}

impl Drop for Session {
  /// Shut down the transport when its owner is released.
  fn drop(&mut self) {
    self.shutdown();
  }
}

/// Send the initial language, version, and full document contents to the server.
fn open_message(path: &Path, language: &str, version: i64, text: &str) -> Value {
  json!({
    "jsonrpc": "2.0", "method": "textDocument/didOpen",
    "params": { "textDocument": { "uri": file_uri(path), "languageId": language, "version": version, "text": text } },
  })
}

/// Reads the body of one protocol frame. `None` at the end of the input and for anything malformed or over the limits: the headers
/// may hold [`MAX_HEADER`] bytes and the body [`MAX_BODY`], so a broken server cannot make the app hold more than that.
pub fn read_frame(input: &mut impl BufRead) -> Option<Vec<u8>> {
  let mut length = None;
  let mut budget = MAX_HEADER;
  loop {
    let mut line = String::new();
    let read = (&mut *input).take(budget).read_line(&mut line).ok()?;
    if read == 0 || !line.ends_with('\n') {
      return None;
    }
    budget -= read as u64;
    let line = line.trim();
    if line.is_empty() {
      break;
    }
    if let Some((name, value)) = line.split_once(':') {
      if name.eq_ignore_ascii_case("content-length") {
        if length.is_some() {
          return None;
        }
        length = value.trim().parse::<usize>().ok().filter(|length| *length > 0 && *length <= MAX_BODY);
        length?;
      }
    }
  }
  let mut body = vec![0; length?];
  input.read_exact(&mut body).ok()?;
  Some(body)
}

/// Read bounded protocol frames until EOF or a malformed message stops the session.
fn read_messages(mut input: BufReader<impl Read>, shared: &Shared, updates: &mut Sender<Update>) {
  while let Some(body) = read_frame(&mut input) {
    let Ok(message) = serde_json::from_slice::<Value>(&body) else { return };
    handle(&message, shared, updates);
  }
}

/// Route a JSON-RPC reply, request, or notification to its session handler.
fn handle(message: &Value, shared: &Shared, updates: &mut Sender<Update>) {
  let Ok(mut state) = shared.state.lock() else { return };
  if state.stopped {
    return;
  }
  let method = message.get("method").and_then(Value::as_str);
  let id = message.get("id");
  match (method, id) {
    (Some(method), Some(id)) => {
      let result = if method == "workspace/configuration" {
        let count = message.pointer("/params/items").and_then(Value::as_array).map_or(0, Vec::len);
        json!({ "result": vec![Value::Null; count] })
      } else if matches!(method, "client/registerCapability" | "client/unregisterCapability" | "window/workDoneProgress/create") {
        json!({ "result": null })
      } else {
        json!({ "error": { "code": -32601, "message": "Method not supported" } })
      };
      let mut response = json!({ "jsonrpc": "2.0", "id": id });
      response.as_object_mut().unwrap().extend(result.as_object().unwrap().clone());
      shared.write(&mut state, response);
    }
    (Some("textDocument/publishDiagnostics"), None) => {
      let params = &message["params"];
      let Some(path) = params["uri"].as_str().and_then(file_path) else { return };
      let Some(document) = state.documents.get(&path) else { return };
      if params["version"].as_i64().is_some_and(|version| version != document.version) {
        return;
      }
      if !report(updates, path, document.version, &params["diagnostics"]) {
        state.stop();
      }
    }
    (None, Some(id)) => {
      let Some(id) = id.as_i64() else { return };
      if id == 0 {
        if state.ready {
          return;
        }
        if !message["result"].is_object()
          || message.pointer("/result/capabilities/positionEncoding").and_then(Value::as_str).is_some_and(|encoding| encoding != "utf-16")
        {
          state.stop();
          return;
        }
        state.semantic_legend = Legend::from_provider(&message["result"]["capabilities"]["semanticTokensProvider"]);
        state.supports_pull_diagnostics = message.pointer("/result/capabilities/diagnosticProvider").is_some_and(Value::is_object);
        shared.write(&mut state, json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
        let sync = &message["result"]["capabilities"]["textDocumentSync"];
        let formatting = &message["result"]["capabilities"]["documentFormattingProvider"];
        state.formatting = formatting == &Value::Bool(true) || formatting.is_object();
        let range_formatting = &message["result"]["capabilities"]["documentRangeFormattingProvider"];
        state.range_formatting = range_formatting == &Value::Bool(true) || range_formatting.is_object();
        state.incremental_sync = sync.as_u64().or_else(|| sync["change"].as_u64()) == Some(2);
        // While holding the same lock used by sync and requests, enqueue didOpen for the latest copy of each file.
        let documents = std::mem::take(&mut state.documents);
        for (path, document) in &documents {
          if let Some(language) = language_id(path) {
            shared.write(&mut state, open_message(path, language, document.version, &document.text));
            shared.diagnostics(&mut state, path, document.version);
            shared.semantic_tokens(&mut state, path, document.version);
          }
        }
        if !state.stopped {
          state.documents = documents;
          state.ready = true;
        }
      } else if let Some(pending) = state.pending.remove(&id).filter(|pending| pending.deadline > Instant::now()) {
        match pending.reply {
          Reply::Request(sender) => {
            let response = match message.get("error") {
              Some(error) => Err(error["message"].as_str().unwrap_or("The language server rejected the request.").to_owned()),
              None => Ok(message["result"].clone()),
            };
            let _ = sender.send(response);
          }
          Reply::Semantic(path, version) => {
            if let Some((document, legend)) = state.documents.get(&path).zip(state.semantic_legend.as_ref()) {
              if document.version == version && message.get("error").is_none() {
                // Decode away from the session lock so applying an edit never waits for the token scan.
                let (text, legend) = (document.text.clone(), legend.clone());
                drop(state);
                let tokens = legend.decode(&text, &message["result"]);
                let _ = updates.try_send(Update { path, version, kind: UpdateKind::Semantic(tokens) });
              }
            }
          }
          Reply::Diagnostic(path, version) => {
            if state.documents.get(&path).is_some_and(|document| document.version == version)
              && message["result"]["kind"].as_str() == Some("full")
              && !report(updates, path, version, &message["result"]["items"])
            {
              state.stop();
            }
          }
        }
      }
    }
    _ => {}
  }
}

/// Convert diagnostics to an update associated with the document version.
fn report(updates: &mut Sender<Update>, path: PathBuf, version: i64, diagnostics: &Value) -> bool {
  const MAX_DIAGNOSTICS: usize = 5000;
  let problems = diagnostics.as_array().map(|items| items.iter().take(MAX_DIAGNOSTICS).filter_map(problem).collect()).unwrap_or_default();
  updates.try_send(Update { path, version, kind: UpdateKind::Problems(problems) }).is_ok()
}

/// Decode a server diagnostic into the range and severity shown by the editor.
fn problem(item: &Value) -> Option<Problem> {
  let number = |pointer: &str| item.pointer(pointer).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok());
  Some(Problem {
    line: number("/range/start/line")?,
    column: number("/range/start/character")?,
    end_line: number("/range/end/line")?,
    end_column: number("/range/end/character")?,
    severity: match item.get("severity").and_then(Value::as_u64) {
      Some(2) => Severity::Warning,
      Some(3) => Severity::Info,
      Some(4) => Severity::Hint,
      _ => Severity::Error,
    },
    message: item.get("message")?.as_str()?.to_string(),
    code: item.get("code").map(|code| code.as_str().map_or_else(|| code.to_string(), str::to_string)),
    source: item.get("source").and_then(Value::as_str).map(str::to_string),
  })
}

/// The places of a definition answer: one location, a list of them, or a list of links; anything else is no place.
pub fn parse_locations(result: &Value) -> Vec<Location> {
  let items: Vec<&Value> = match result {
    Value::Array(items) => items.iter().collect(),
    Value::Object(_) => vec![result],
    _ => Vec::new(),
  };
  items
    .into_iter()
    .filter_map(|item| {
      let number = |pointer: &str| item.pointer(pointer).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok());
      let (uri, range) = if item.get("targetUri").is_some() { ("/targetUri", "/targetSelectionRange") } else { ("/uri", "/range") };
      let origin = (|| {
        let from = |pointer: &str| item.pointer(pointer).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok());
        Some((
          from("/originSelectionRange/start/line")?,
          from("/originSelectionRange/start/character")?,
          from("/originSelectionRange/end/line")?,
          from("/originSelectionRange/end/character")?,
        ))
      })();
      Some(Location {
        path: file_path(item.pointer(uri)?.as_str()?)?,
        line: number(&format!("{range}/start/line"))?,
        column: number(&format!("{range}/start/character"))?,
        end_line: number(&format!("{range}/end/line"))?,
        end_column: number(&format!("{range}/end/character"))?,
        origin,
      })
    })
    .collect()
}
