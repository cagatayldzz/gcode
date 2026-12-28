//! The problems a language server finds in the open files: red and yellow underlines in the editor, the counts in the status
//! bar and the list in the Problems panel.

use super::*;
use crate::strings::{tr, trf};
use futures::StreamExt as _;
use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity, Position};
use gpui_kit::component::{button::Button, notification::Notification};
use ws_language::{Problem, Server, Session, Severity, UpdateKind};

/// Identifies the notice that offers a language server, so the button can close it.
struct LanguageServerOffer;

/// Identifies the notice about a server that could not start, one per language, so it is not stacked twice.
struct LanguageServerUnavailable;

/// How long typing pauses before the language server is told the new text.
const SYNC_DELAY: Duration = Duration::from_millis(300);

/// A running language server and the task that takes in what it reports.
pub(super) struct ProjectLanguage {
  session: Arc<Session>,
  _task: Task<()>,
}

/// The problems of one file, errors and warnings only, in the order they appear in the text.
pub(crate) struct FileProblems {
  pub path: PathBuf,
  pub problems: Vec<Problem>,
}

impl EditorPanel {
  /// What the profile says about the servers.
  fn server_settings(&self, cx: &App) -> ws_language::ServerSettings {
    self.tab_preferences.as_ref().map(|store| server_settings(&store.0.read(cx).preferences)).unwrap_or_default()
  }

  /// Applies a changed choice of servers: stops the running ones so the next sync starts the ones now chosen.
  pub(crate) fn refresh_language_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.server_settings(cx) != self.applied_server_settings {
      self.restart_language_servers(window, cx);
    }
  }

  /// Stops every server of this group and starts the one of the shown file again, with a fresh restart allowance.
  pub(crate) fn restart_language_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.applied_server_settings = self.server_settings(cx);
    let Some(root) = self.trusted_language_root.clone() else { return };
    self.disable_language_servers(cx);
    self.language_hint_given = false;
    self.trusted_language_root = Some(root);
    if let Some(path) = self.active_file().map(Path::to_path_buf) {
      self.sync_problems(&path, window, cx);
    }
    cx.notify();
  }

  /// The servers of this group that are running, for the settings page.
  pub(crate) fn running_language_servers(&self) -> Vec<ws_language::ServerKey> {
    self
      .languages
      .iter()
      .filter(|(_, language)| language.as_ref().is_some_and(|language| language.session.is_running()))
      .map(|(key, _)| key.clone())
      .collect()
  }

  /// Keep the language server in sync with the file currently shown in the editor.
  pub(crate) fn sync_shown_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if !self.servers.contains_key(path) {
      self.sync_problems(path, window, cx);
    }
  }

  /// Associate the project with its approved server path and start language support.
  pub(crate) fn enable_language_servers(&mut self, project: PathBuf, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.set_root(Some(project), cx);
    if self.trusted_language_root.as_ref() == Some(&root) {
      return;
    }
    self.disable_language_servers(cx);
    self.language_hint_given = false;
    self.trusted_language_root = Some(root);
    if let Some(path) = self.active_file().map(Path::to_path_buf) {
      self.sync_problems(&path, window, cx);
    }
    cx.notify();
  }

  /// Close the language session and clear its editor diagnostics.
  pub(crate) fn disable_language_servers(&mut self, cx: &mut Context<Self>) {
    self.trusted_language_root = None;
    self.sync_tasks.clear();
    for (path, server) in &self.servers {
      if let Some(file) = server.as_ref().and_then(|_| self.files.get_mut(path)) {
        file.clear_server_overlays(cx);
      }
    }
    self.servers.clear();
    for language in self.languages.values().flatten() {
      language.session.shutdown();
    }
    self.languages.clear();
    self.language_restarts.clear();
    for (path, _) in std::mem::take(&mut self.problems) {
      self.take_problems(path, Vec::new(), cx);
    }
    cx.notify();
  }

  /// The files under `root` that have problems, sorted by path.
  pub fn problems_under(&self, root: &Path) -> Vec<FileProblems> {
    let mut found: Vec<FileProblems> = self
      .problems
      .iter()
      .filter(|(path, problems)| path.starts_with(root) && !problems.is_empty())
      .map(|(path, problems)| FileProblems { path: path.clone(), problems: problems.clone() })
      .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
  }

  /// Tells the language server the text of a file, starting the project's server the first time.
  pub(super) fn sync_problems(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if self.read_only || self.trusted_language_root.is_none() || ws_language::language_id(path).is_none() {
      return;
    }
    let Some(file) = self.files.get(path) else { return };
    // Large-file mode: a big file is not sent to a language server, which would re-parse it on every keystroke.
    if !crate::large_file::features_for(file.bytes as u64).language_server {
      return;
    }
    let settings = self.server_settings(cx);
    let server = self
      .servers
      .entry(path.to_path_buf())
      .or_insert_with(|| ws_language::find_server_with(path, self.trusted_language_root.as_deref(), &settings))
      .clone();
    self.applied_server_settings = settings;
    let Some(server) = server else {
      // The settings were stored as the applied ones just above; the offer reads them from there.
      let applied = self.applied_server_settings.clone();
      self.offer_language_server(path, &applied, window, cx);
      return;
    };
    let text = file.state.read(cx).value();
    // The first file of a server starts it; the rest reuse the session.
    if let std::collections::hash_map::Entry::Vacant(slot) = self.languages.entry(server.key()) {
      slot.insert(Self::start_language(&server, window, cx));
    }
    if let Some(Some(language)) = self.languages.get(&server.key()) {
      language.session.sync(path, &text);
    }
  }

  /// Offers to turn on the server of a language, once, when the first file of that language is opened in a trusted project and the
  /// server is off but its program is installed. The notice stays until it is closed, and its button turns the server on.
  fn offer_language_server(&mut self, path: &Path, settings: &ws_language::ServerSettings, window: &mut Window, cx: &mut Context<Self>) {
    let Some(store) = self.tab_preferences.clone() else { return };
    let Some(family) = ws_language::language_id(path).map(ws_language::family_of) else { return };
    // Nothing to offer for a server the user already chose, or one that was offered before.
    if !settings.disabled.contains(family) || store.0.read(cx).preferences.offered_language_servers.iter().any(|name| name == family) {
      return;
    }
    // An offer is only useful when turning the server on would start something.
    let on = ws_language::ServerSettings { disabled: Default::default(), programs: settings.programs.clone() };
    if ws_language::find_server_with(path, self.trusted_language_root.as_deref(), &on).is_none() {
      return;
    }
    // Remembered first, so the same language is never offered twice, whatever the user does with the notice.
    store.update(cx, |preferences| preferences.offered_language_servers.push(family.to_owned()));
    let label = ws_language::ADAPTERS.iter().find(|adapter| adapter.family == family).map_or(family, |adapter| adapter.label);
    let family = family.to_owned();
    window.push_notification(
      Notification::info(trf("problemsLabelLanguage", &[&label]))
        .title(tr("problemsLanguageServer"))
        .action(move |_, _, _| {
          let (store, family) = (store.clone(), family.clone());
          Button::new("turn-on-language-server").primary().small().label(tr("problemsTurnOn")).on_click(move |_, window, cx| {
            store.update(cx, |preferences| {
              if !preferences.enabled_language_servers.contains(&family) {
                preferences.enabled_language_servers.push(family.clone());
              }
            });
            window.remove_notification::<LanguageServerOffer>(cx);
          })
        })
        .id::<LanguageServerOffer>(),
      cx,
    );
  }

  /// Start the server and retain the task that receives document updates.
  fn start_language(server: &Server, window: &mut Window, cx: &mut Context<Self>) -> Option<ProjectLanguage> {
    let (session, mut updates) = match Session::start(server) {
      Ok(started) => started,
      Err(error) => {
        window.push_notification(crate::failure(trf("problemsStartLanguageFailed", &[&error])), cx);
        return None;
      }
    };
    let session = Arc::new(session);
    let connection = session.clone();
    let server = server.clone();
    let task = cx.spawn_in(window, async move |this, cx| {
      while let Some(update) = updates.next().await {
        if this
          .update(cx, |this, cx| {
            if this
              .files
              .get(&update.path)
              .is_some_and(|file| connection.matches_document(&update.path, update.version, &file.state.read(cx).value()))
            {
              // Diagnostics and semantic colors arrive separately from the same versioned connection.
              match update.kind {
                UpdateKind::Problems(problems) => this.take_problems(update.path, problems, cx),
                UpdateKind::Semantic(tokens) => {
                  if let Some(file) = this.files.get_mut(&update.path) {
                    file.semantic.get_or_insert_with(|| semantic_colors::SemanticColors::new(&file.state, cx)).set(&file.state, tokens, cx);
                  }
                }
              }
            }
          })
          .is_err()
        {
          return;
        }
      }
      let (started, detail) = (connection.started(), connection.exit_detail());
      let wait = this.update_in(cx, |this, window, cx| this.language_disconnected(&server, started, &detail, window, cx)).unwrap_or(None);
      let Some(wait) = wait else { return };
      cx.background_executor().timer(wait).await;
      let _ = this.update_in(cx, |this, window, cx| {
        let files = this.language_files(&server);
        if files.is_empty() {
          this.languages.remove(&server.key());
          return;
        }
        let replacement = Self::start_language(&server, window, cx);
        this.languages.insert(server.key(), replacement);
        if let Some(Some(language)) = this.languages.get(&server.key()) {
          for path in files {
            if let Some(file) = this.files.get(&path) {
              language.session.sync(&path, &file.state.read(cx).value());
            }
          }
        }
        cx.notify();
      });
    });
    Some(ProjectLanguage { session, _task: task })
  }

  /// Collect the project buffers that can be reported to the server.
  fn language_files(&self, wanted: &Server) -> Vec<PathBuf> {
    self.servers.iter().filter_map(|(path, server)| server.as_ref().filter(|server| server.key() == wanted.key()).map(|_| path.clone())).collect()
  }

  /// Clear stale server state and decide whether to restart the connection, and after how long. The waits double with every stop
  /// that happens within five minutes; after five the server is left stopped and the notification says how to start it again.
  /// A server that never answered the initialization (a program that is not really installed, a wrong version) is not restarted at
  /// all: it would stop the same way every time, so one notification names the reason and how to install it.
  fn language_disconnected(&mut self, server: &Server, started: bool, detail: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Duration> {
    let files = self.language_files(server);
    if files.is_empty() {
      return None;
    }
    for path in files {
      if let Some(file) = self.files.get_mut(&path) {
        file.clear_server_overlays(cx);
      }
      self.take_problems(path, Vec::new(), cx);
    }
    if !started {
      let install = ws_language::ADAPTERS.iter().find(|adapter| adapter.family == server.family).map(|adapter| adapter.install).unwrap_or_default();
      // The server's own sentence often ends with a full stop already, and the message adds its own.
      let reason = if detail.is_empty() { tr("problemsStoppedRight").to_string() } else { detail.trim_end_matches('.').to_string() };
      // A program that is simply not installed gets a short sentence with the fix, not the toolchain's own long error.
      let missing = ["Unknown binary", "not found", "No such file"].iter().any(|marker| reason.contains(marker));
      // A missing program is only something to install, so it warns; any other reason is shown as a failure.
      let notice = if missing && !install.is_empty() {
        crate::warning(trf("problemsLanguageServerNot", &[&server.family, &install]))
      } else {
        crate::failure(trf("problemsLanguageServerFailed", &[&server.family, &reason, &install]))
      };
      // Both are set right on the Language servers page, so the notice leads there and closes, and stays until then.
      let panel = cx.weak_entity();
      let notice = notice.id1::<LanguageServerUnavailable>(server.family).action(move |_, _, cx| {
        let panel = panel.clone();
        Button::new("open-language-server-settings").small().outline().label(tr("problemsOpenSettings")).on_click(cx.listener(
          move |notice, _, window, cx| {
            notice.dismiss(window, cx);
            let _ = panel.update(cx, |_, cx| cx.emit(LanguageSettingsRequested));
          },
        ))
      });
      window.push_notification(notice, cx);
      return None;
    }
    let wait = self.language_restarts.entry(server.key()).or_default().next(std::time::Instant::now());
    match wait {
      Some(wait) => {
        window.push_notification(
          crate::failure(trf("problemsLanguageServerDisconnected", &[&server.family, &format_args!("{:.1}", wait.as_secs_f32())])),
          cx,
        );
      }
      None => {
        window.push_notification(crate::failure(trf("problemsLanguageServerStopped", &[&server.family])), cx);
      }
    }
    wait
  }

  /// Tells the language server again after typing pauses.
  pub(super) fn schedule_problem_sync(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if self.trusted_language_root.is_none() || ws_language::language_id(path).is_none() {
      return;
    }
    let owner = path.to_path_buf();
    let task = cx.spawn_in(window, async move |this, cx| {
      cx.background_executor().timer(SYNC_DELAY).await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.sync_tasks.remove(&owner);
        this.sync_problems(&owner, window, cx);
      });
    });
    self.sync_tasks.insert(path.to_path_buf(), task);
  }

  /// Draws what the server found in a file under its text, and keeps it for the status bar and the Problems panel.
  fn take_problems(&mut self, path: PathBuf, mut problems: Vec<Problem>, cx: &mut Context<Self>) {
    let Some(file) = self.files.get(&path) else { return };
    let text = file.state.read(cx).text();
    for problem in &mut problems {
      let start = super::definitions::editor_position(text, Position::new(problem.line, problem.column));
      let end = super::definitions::editor_position(text, Position::new(problem.end_line, problem.end_column));
      (problem.line, problem.column, problem.end_line, problem.end_column) = (start.line, start.character, end.line, end.character);
    }
    problems.retain(|problem| {
      matches!(problem.severity, Severity::Error | Severity::Warning) && (problem.line, problem.column) <= (problem.end_line, problem.end_column)
    });
    problems.sort_by_key(|problem| (problem.line, problem.column));
    file.state.update(cx, |state, cx| {
      let text = state.text().clone();
      if let Some(set) = state.diagnostics_mut() {
        set.reset(&text);
        // Kit opens one hover per position. Group messages that start there while keeping each original problem for navigation and fixes.
        set.extend(problems.chunk_by(|left, right| (left.line, left.column) == (right.line, right.column)).map(diagnostic));
      }
      cx.notify();
    });
    if problems.is_empty() {
      self.problems.remove(&path);
    } else {
      self.problems.insert(path, problems);
    }
    cx.notify();
  }

  /// The language server that serves a file, if one runs.
  pub(super) fn session_for(&self, path: &Path) -> Option<Arc<Session>> {
    let server = self.servers.get(path)?.as_ref()?;
    let session = &self.languages.get(&server.key())?.as_ref()?.session;
    session.is_running().then(|| session.clone())
  }

  /// Forgets a file's problems and tells the server it is closed.
  pub(super) fn release_problems(&mut self, path: &Path) {
    self.problems.remove(path);
    self.sync_tasks.remove(path);
    if let Some(Some(server)) = self.servers.remove(path) {
      if let Some(Some(language)) = self.languages.get(&server.key()) {
        language.session.close(path);
      }
      // The last file of a server was closed: its process has nothing left to do, so it is stopped instead of idling for the whole
      // session. Opening a file of that project starts it again.
      let still_used = self.servers.values().flatten().any(|other| other.key() == server.key());
      if !still_used {
        if let Some(Some(language)) = self.languages.remove(&server.key()) {
          language.session.shutdown();
        }
        self.language_restarts.remove(&server.key());
      }
    }
  }
}

// Keep the overlays owned by the buffer and clear them together when its server disappears.
impl ReadyFile {
  /// Dismiss transient language UI and remove cached symbol colors.
  fn clear_server_overlays(&mut self, cx: &mut App) {
    self.state.update(cx, |state, cx| state.dismiss_lsp_overlays(cx));
    if let Some(semantic) = &mut self.semantic {
      semantic.clear(cx);
    }
  }
}

/// Build the selectable Markdown card and underline for problems at the same start position.
fn diagnostic(problems: &[Problem]) -> Diagnostic {
  let problem = &problems[0];
  let end = problems.iter().map(|problem| (problem.end_line, problem.end_column)).max().unwrap_or((problem.end_line, problem.end_column));
  let severity =
    if problems.iter().any(|problem| problem.severity == Severity::Error) { DiagnosticSeverity::Error } else { DiagnosticSeverity::Warning };
  let message = problems
    .iter()
    .map(|problem| {
      let label = if problem.severity == Severity::Error { tr("problemsError") } else { tr("problemsWarning") };
      let description = crate::components::plain_markdown(&problem.message);
      let origin = problem_origin(problem);
      if origin.is_empty() {
        format!("**{label}** · {description}")
      } else {
        format!("**{label}** · {description} · *{}*", crate::components::plain_markdown(&origin))
      }
    })
    .collect::<Vec<_>>()
    .join("\n\n");
  Diagnostic {
    range: Position { line: problem.line, character: problem.column }..Position { line: end.0, character: end.1 },
    severity,
    message: message.into(),
    ..Default::default()
  }
}

/// Format the source and code shared by the hover and Problems panel.
pub(crate) fn problem_origin(problem: &Problem) -> String {
  match (&problem.source, &problem.code) {
    (Some(source), Some(code)) => format!("{source}({code})"),
    (None, Some(code)) => code.clone(),
    (Some(source), None) => source.clone(),
    (None, None) => String::new(),
  }
}

impl EditorPanel {
  /// Move to the next or previous diagnostic in the active file, wrapping at the boundary.
  pub(crate) fn next_diagnostic(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.active_file().map(Path::to_path_buf) else { return false };
    let Some(file) = self.files.get(&path) else { return false };
    let cursor = file.state.read(cx).cursor_position();
    let mut locations: Vec<_> = self.problems.get(&path).into_iter().flatten().map(|problem| (problem.line, problem.column)).collect();
    locations.sort_unstable();
    locations.dedup();
    let current = (cursor.line, cursor.character);
    // The strict comparison skips a diagnostic already under the caret.
    let target = if backwards {
      locations.iter().rfind(|&&point| point < current).or_else(|| locations.last())
    } else {
      locations.iter().find(|&&point| point > current).or_else(|| locations.first())
    };
    let Some(&(line, column)) = target else { return false };
    self.reveal_position(&path, line as usize, column as usize, window, cx);
    self.focus_document(window, cx);
    true
  }
}

/// The server choices stored in the profile's preferences.
pub(crate) fn server_settings(preferences: &ws_storage::Preferences) -> ws_language::ServerSettings {
  ws_language::ServerSettings {
    // A server is off until the user turned it on, so the families not listed are the disabled ones.
    disabled: ws_language::ADAPTERS
      .iter()
      .map(|adapter| adapter.family)
      .filter(|family| !preferences.enabled_language_servers.iter().any(|name| name == family))
      .map(str::to_owned)
      .collect(),
    programs: preferences.language_server_programs.clone(),
  }
}
