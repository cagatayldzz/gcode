//! The editor area: tabs of code editors.

use crate::close_order::CloseOrder;
use crate::disk_seen::SeenFiles;
use crate::find_bar::FindBar;
use crate::line_styles::line_styles;
use crate::model_viewer::ModelViewer;
use crate::strings::{tr, trf};
pub(crate) use crate::syntax::language_for;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  base::input::{FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope, TabSize},
  component::{
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelControl, PanelEvent},
    input::EditorState,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  collections::{HashMap, HashSet},
  fs,
  io::{self, Read as _},
  ops::Range,
  path::Path,
  path::PathBuf,
  rc::Rc,
  sync::Arc,
  time::Duration,
};
use ws_index::highlight::{Highlights, Language};

mod breakpoints;
mod definitions;
mod folding;
mod formatting;
pub(crate) mod git_changes;
mod indentation;
mod line_highlighter;
mod preview_types;
use crate::structured_view::{HexView, StructuredView};
use preview_types::{ImagePreview, PreviewFormat};
pub(crate) mod problems;
mod rename;
pub(crate) use rename::RenamePlan;
mod selection_matches;
mod semantic_colors;
mod tab_actions;
pub(crate) use problems::problem_origin;
mod editing;
mod opening;
mod recovery;
mod recovery_writer;
mod save;
mod svg_preview;
mod symbols;
mod tab_strip;
mod view;

pub(crate) use definitions::{LanguageHint, OpenLocation};
pub(crate) use save::SaveOutcome;

use indentation::FileIndentation;
use problems::ProjectLanguage;
use recovery_writer::{RecoveryWriter, Snapshot};
use svg_preview::{SvgDocument, SvgPreview};
use ws_language::{Problem, Server};
use ws_storage::{FileVersion, ProjectEditorSettings};

/// Files larger than this are not opened: the editor reads the whole text.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;

/// The limit for a file a definition leads to: declaration files of large libraries are several megabytes.
const MAX_DEFINITION_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// The highlighter loads the syntax definitions on its first use and compiles each language the first time it is
/// drawn, which takes up to a tenth of a second. So a few lines of each common language are drawn out of sight
/// shortly after the window opens, one every `WARMUP_STEP`, and not when the user opens a file.
/// Files larger than this are not prepared by hovering: drawing them out of sight would stall the window. They open
/// on click, with their highlighting finishing in the background.
const PREFETCH_MAX_BYTES: u64 = 100 * 1024;

/// How long a prefetched editor stays drawn out of sight: long enough for a frame or two.
const PREVIEW_TIME: Duration = Duration::from_millis(500);

const WARMUP_DELAY: Duration = Duration::from_millis(1000);
const WARMUP_STEP: Duration = Duration::from_millis(250);
const WARMUP_SAMPLES: [(&str, &str); 14] = [
  ("rust", "// a\nfn main() {\n  let x: Vec<u8> = vec![1];\n  println!(\"{x:?}\");\n}\n"),
  ("toml", "# a\n[package]\nname = \"a\"\nversion = \"1.0\"\n"),
  ("markdown", "# Title\n\nText with `code` and [a link](https://a.b).\n\n- item\n"),
  ("json", "{\n  \"a\": [1, true, null],\n  \"b\": \"c\"\n}\n"),
  ("typescript", "// a\nconst x: number = 1;\nfunction f(a: string): void {}\n"),
  ("javascript", "// a\nconst x = 1;\nfunction f(a) { return `${a}`; }\n"),
  ("html", "<!doctype html>\n<div class=\"a\">text</div>\n"),
  ("css", "/* a */\n.a { color: #fff; margin: 0 }\n"),
  ("python", "# a\ndef f(a: int) -> str:\n    return f\"{a}\"\n"),
  ("bash", "# a\nset -e\necho \"$HOME\" | grep a\n"),
  ("yaml", "# a\na:\n  - b\n  - c: 1\n"),
  ("swift", "// a\nlet x: Int = 1\nfunc f() -> String { \"a\" }\n"),
  ("kotlin", "// a\nval x: Int = 1\nfun f(): String = \"a\"\n"),
  ("go", "// a\npackage main\nfunc main() { x := 1 }\n"),
];

/// A file whose editor is ready.
struct ReadyFile {
  state: Entity<EditorState>,
  indentation: FileIndentation,
  _indentation_task: Task<()>,
  /// The file outline and its pending background refresh.
  symbols: Arc<[symbols::Symbol]>,
  _symbol_task: Option<Task<()>>,
  /// The JSX closing lines from the latest outline parse and the observer that preserves them.
  jsx_closers: Vec<FoldRange>,
  _jsx_folds: Option<Subscription>,
  /// Keeps code colors and the fold fill synchronized with the global theme.
  _theme: Subscription,
  /// The approved language server’s symbol overlay, allocated on the first result.
  semantic: Option<semantic_colors::SemanticColors>,
  /// The scroll limit last applied for the folded lines.
  fold_limit: Rc<std::cell::Cell<Option<Pixels>>>,
  git: git_changes::GitChanges,
  git_preview: Option<git_changes::GitPreview>,
  dirty: bool,
  /// The size of the text when it was read; a file with unsaved changes is never dropped, so this is what a droppable one holds.
  bytes: usize,
  /// The editor has been drawn at least once, so its text is already highlighted.
  painted: bool,
  /// The text uses `\r\n` line endings.
  crlf: bool,
  /// Disk contents the buffer was based on, including the original version of a recovered draft.
  disk: Option<FileVersion>,
  _changes: Subscription,
  /// Repaints the panel when the cursor moves, for the position on the path row.
  _cursor: Subscription,
  /// The find and replace widget, made the first time ⌘F is pressed in this file.
  find: Option<(Entity<FindBar>, Subscription)>,
}

/// The tabs of a project and the one that is shown.
#[derive(Default)]
struct Tabs {
  /// The files in the tabs, in tab order.
  items: Vec<PathBuf>,
  /// The tab opened with a single click. The next preview replaces it until it becomes a regular tab.
  preview: Option<PathBuf>,
  pinned: HashSet<PathBuf>,
  active: usize,
  /// Which tab the close shortcut takes next.
  close_order: CloseOrder,
}

impl Tabs {
  /// Resolve the active tab index to a file when the group has one.
  fn current(&self) -> Option<&PathBuf> {
    self.items.get(self.active)
  }

  /// Shows the tab for which `same` is true, or adds `tab` and shows it.
  fn show(&mut self, tab: PathBuf, same: impl Fn(&PathBuf) -> bool) {
    self.close_order.reset();
    self.keep_open(&tab);
    match self.items.iter().position(same) {
      Some(index) => {
        self.items[index] = tab;
        self.active = index;
      }
      None => {
        self.items.push(tab);
        self.active = self.items.len() - 1;
      }
    }
  }

  /// Shows `tab` as a preview: an open tab is only shown, and a new one takes the place of the current preview.
  /// Returns the file whose preview tab was replaced.
  fn show_preview(&mut self, tab: PathBuf) -> Option<PathBuf> {
    self.close_order.reset();
    if let Some(index) = self.items.iter().position(|open| *open == tab) {
      self.active = index;
      return None;
    }
    let slot = self.preview.as_ref().and_then(|preview| self.items.iter().position(|open| open == preview));
    self.preview = Some(tab.clone());
    match slot {
      Some(index) => {
        self.active = index;
        Some(std::mem::replace(&mut self.items[index], tab))
      }
      None => {
        self.items.push(tab);
        self.active = self.items.len() - 1;
        None
      }
    }
  }

  /// Makes the preview tab of `path` a regular tab.
  fn keep_open(&mut self, path: &Path) {
    if self.preview.as_deref() == Some(path) {
      self.preview = None;
    }
  }

  /// Takes away a tab; the one on its right (else on its left) is shown.
  fn remove(&mut self, index: usize) {
    if index >= self.items.len() {
      return;
    }
    let removed = self.items.remove(index);
    self.keep_open(&removed);
    self.pinned.remove(&removed);
    if self.active > index || self.active >= self.items.len() {
      self.active = self.active.saturating_sub(1);
    }
  }
}

/// Identifies how a file tab menu changes the tab layout.
#[derive(Clone, Copy, PartialEq)]
enum TabCommand {
  Close,
  CloseOthers,
  CloseToRight,
  CloseSaved,
  CloseAll,
  KeepOpen,
  Pin,
  Unpin,
}

/// Pairs a tab command with a stable file path.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
struct EditorTabAction(TabCommand, PathBuf);

/// Identifies actions available from a file's location in the editor.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FileLocationCommand {
  CopyPath,
  CopyRelativePath,
  RevealInFinder,
  RevealInExplorer,
}

/// Identifies a location command and the path it acts on.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = app, no_json)]
pub(crate) struct FileLocation(pub FileLocationCommand, pub PathBuf);

/// What the editor area shows now, sent when it changes so the sidebar can select the same file.
pub(crate) enum ActiveTab {
  File(PathBuf),
  Nothing,
}

/// Identifies the file whose text changed and may need to be saved.
pub(crate) struct BufferEdited(pub PathBuf);

// Let the workspace debounce disk writes for edits from either editor group.
impl EventEmitter<BufferEdited> for EditorPanel {}

/// A step of the path above the text was clicked: the window shows that file or folder in the Explorer.
pub(crate) struct BreadcrumbClicked(pub PathBuf);

impl EventEmitter<BreadcrumbClicked> for EditorPanel {}

/// A notice about a language server asked for its page in Settings, which only the window can open.
pub(crate) struct LanguageSettingsRequested;

// The panel cannot open Settings itself, so both editor groups report the request to the window.
impl EventEmitter<LanguageSettingsRequested> for EditorPanel {}

impl EventEmitter<ActiveTab> for EditorPanel {}

/// Owns one group of editor tabs, buffers, previews, and file-specific background work.
pub(crate) struct EditorPanel {
  tabs: Tabs,
  /// Profile settings for the main and split tab strips.
  tab_preferences: Option<crate::settings::Store>,
  /// The group stands in a column beside the side panel, so its strip is as low as the headers of the columns next to it rather
  /// than as tall as the title band.
  side_column: bool,
  /// The window shows the tabs in a row of its own over the side panel and the editor, so the panel leaves them out.
  tabs_above: bool,
  /// The strip of tabs stays drawn, with its line and its controls, while no file is open: the second group of a split has it, so
  /// its top edge lines up with the row of the first.
  empty_strip: bool,
  /// The second group of a split: whether it has the whole area; `None` when the group has no such button.
  maximizing: Option<bool>,
  /// The maximize button belongs to the first group of a split, so it gives the whole area to that group.
  maximizes_first: bool,
  /// Whether the terminal is shown in the lower dock, which lights the button that toggles it.
  bottom_terminal: bool,
  /// Whether a line is drawn under the strip of tabs.
  strip_line: bool,
  /// For the second group of a split: instead of "No file open", a list of the surfaces that can fill it (the simulator only when
  /// there is one).
  surfaces: Option<bool>,
  /// Builds the plus button of the second group's strip; set by the window, which knows what the menu offers.
  group_add: Option<Rc<dyn Fn() -> AnyElement>>,
  /// The active project's working-tree status for labels on file tabs.
  file_status: Rc<HashMap<PathBuf, ws_git::ChangeKind>>,
  read_only: bool,
  /// Editors that are ready, by path. Reopening one is instant and keeps its unsaved text.
  files: HashMap<PathBuf, ReadyFile>,
  images: HashMap<PathBuf, ImagePreview>,
  svg_source: std::collections::HashSet<PathBuf>,
  /// The files whose line wrapping was switched from how their language starts, kept so that a reopened editor follows it.
  wrap_switched: std::collections::HashSet<PathBuf>,
  /// The Markdown tabs that show their formatted text beside the source.
  markdown_preview: std::collections::HashSet<PathBuf>,
  /// The text the drawn Markdown preview shows; gone after a frame that draws none.
  markdown_text: Option<crate::preview_text::PreviewText>,
  /// How often a Markdown preview was opened here: its images are looked up again each time.
  markdown_previews_opened: u64,
  /// The tree or table views shown beside the source of JSON, CSV and TSV tabs.
  structured_preview: HashMap<PathBuf, Entity<StructuredView>>,
  /// The versions saving replaced, for the profile of this editor.
  history: Option<ws_storage::LocalHistory>,
  /// What each project that is not open was showing.
  saved: HashMap<PathBuf, Tabs>,
  /// Paths in `files`, least recently used first.
  recent: Vec<PathBuf>,
  /// Tabs whose editor was dropped to save memory, with where the cursor was.
  evicted: HashMap<PathBuf, gpui_kit::component::input::Position>,
  /// A few lines of code drawn out of sight so the first real file of a language does not pay for its highlighter.
  warmup: Option<Entity<EditorState>>,
  _warmup_task: Task<()>,
  _refresh_task: Task<()>,
  _git_watch: Option<Task<()>>,
  git_operation: Option<Task<()>>,
  /// The editor of a file the pointer rests on, drawn out of sight so its highlighting is done before the click.
  preview: Option<Entity<EditorState>>,
  preview_epoch: u64,
  focus_handle: FocusHandle,
  search_report: Option<(SharedString, Entity<EditorState>)>,
  search_reveal: Option<(EntityId, usize)>,
  report_active: bool,
  replacement_files: std::collections::HashSet<PathBuf>,
  recovery: Option<Arc<RecoveryWriter>>,
  recovery_pending: HashSet<PathBuf>,
  _recovery_task: Option<Task<()>>,
  _checkpoint_task: Option<Task<()>>,
  recovery_loading: bool,
  /// The run of "Add Next Occurrence" in progress: the file, the selection it started from and where the last occurrence ended.
  occurrences: Option<(PathBuf, Range<usize>, usize)>,
  /// The canonical root approved for language servers while this project is active.
  trusted_language_root: Option<PathBuf>,
  /// Whether the user was told, in this window, that a language server is needed for what they tried.
  language_hint_given: bool,
  /// The language server of each project (by its root) that has one, or `None` when it would not start.
  languages: HashMap<ws_language::ServerKey, Option<ProjectLanguage>>,
  /// How often each server stopped lately, to space out and finally stop restarting it.
  language_restarts: HashMap<ws_language::ServerKey, ws_language::Backoff>,
  /// The server choices the running servers were started with.
  applied_server_settings: ws_language::ServerSettings,
  /// The server each open file belongs to, or `None` when no server handles the file.
  servers: HashMap<PathBuf, Option<Server>>,
  /// The errors and warnings of each file, as the server last reported them.
  problems: HashMap<PathBuf, Vec<Problem>>,
  /// Waits for typing to pause before a file's text goes to its language server.
  sync_tasks: HashMap<PathBuf, Task<()>>,
  /// Files a definition led to, which may be larger than `MAX_FILE_BYTES`.
  large_ok: HashSet<PathBuf>,
  /// The open project's folder: the breadcrumb path starts below it.
  root: Option<PathBuf>,
  editor_settings: HashMap<PathBuf, ProjectEditorSettings>,
  /// What each project's config folder sets in `settings.json`: it counts above the settings the user saved for the project.
  config_overrides: HashMap<PathBuf, ws_storage::EditorOverrides>,
}

impl EditorPanel {
  /// Initialize the editor group and retain the tasks that warm and refresh its buffers.
  pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    Self::with_read_only(false, window, cx)
  }

  /// Build a read-only editor group used for the Explorer side preview.
  pub fn side_preview(window: &mut Window, cx: &mut Context<Self>) -> Self {
    Self::with_read_only(true, window, cx)
  }

  /// The editor of an open text file.
  pub(crate) fn buffer_state(&self, path: &Path) -> Option<Entity<EditorState>> {
    self.files.get(path).map(|file| file.state.clone())
  }

  /// Tell the window which editor group already owns the path.
  pub(crate) fn contains_buffer(&self, path: &Path) -> bool {
    self.files.contains_key(path) || self.images.contains_key(path)
  }

  /// Identify a buffer that should not be moved out of this group.
  pub(crate) fn protects_buffer(&self, path: &Path) -> bool {
    self.tabs.items.iter().any(|item| item == path)
      || self.saved.values().any(|tabs| tabs.items.iter().any(|item| item == path))
      || self.is_dirty(path)
  }

  /// Guard actions that would change tab ownership while drafts are being restored.
  pub(crate) fn recovery_is_loading(&self) -> bool {
    self.recovery_loading
  }

  /// Send keyboard focus to the current editor document when one is available.
  pub(crate) fn focus_document(&self, window: &mut Window, cx: &mut App) {
    let focus =
      self.active_file().and_then(|file| self.files.get(file)).map_or_else(|| self.focus_handle.clone(), |file| file.state.read(cx).focus_handle(cx));
    window.defer(cx, move |window, cx| focus.focus(window, cx));
  }

  /// Expose the approved project root to another editor group in the same window.
  pub(crate) fn trusted_root(&self) -> Option<PathBuf> {
    self.trusted_language_root.clone()
  }

  /// Whether a formatter can serve the file: a language server's language, or a program that formats it.
  pub(crate) fn can_format(&self, path: &Path) -> bool {
    ws_language::language_id(path).is_some() || ws_language::find_formatter(path, self.trusted_language_root.as_deref()).is_some()
  }

  /// Tell the workspace whether this group has visible documents.
  pub fn has_tabs(&self) -> bool {
    !self.tabs.items.is_empty()
  }

  /// Check for dirty editor buffers before replacing or closing the group.
  pub(crate) fn has_unsaved_tabs(&self) -> bool {
    self.tabs.items.iter().any(|path| self.is_dirty(path))
  }

  /// Configure a group so preview tabs cannot edit their buffers.
  fn with_read_only(read_only: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let warmup_task = cx.spawn_in(window, async move |this, cx| {
      cx.background_executor().timer(WARMUP_DELAY).await;
      for (language, sample) in WARMUP_SAMPLES {
        let shown = this.update_in(cx, |this, window, cx| {
          this.warmup = Some(cx.new(|cx| EditorState::new(window, cx).language(language).default_value(sample)));
          cx.notify();
        });
        if shown.is_err() {
          return;
        }
        cx.background_executor().timer(WARMUP_STEP).await;
      }
      let _ = this.update(cx, |this, cx| {
        this.warmup = None;
        cx.notify();
      });
    });
    let refresh_task = cx.spawn_in(window, async move |this, cx| {
      // What the file system said about each file when it was last found unchanged, so that it is not read again for nothing.
      let mut seen = SeenFiles::default();
      loop {
        cx.background_executor().timer(Duration::from_secs(2)).await;
        let Ok(files) = this.update(cx, |this, _| {
          this
            .files
            .iter()
            .filter(|(_, file)| !file.dirty)
            .map(|(path, file)| (path.clone(), file.state.entity_id(), file.disk.clone()))
            .collect::<Vec<_>>()
        }) else {
          break;
        };
        let work = cx.background_executor().spawn(async move {
          let changes = files
            .into_iter()
            .filter_map(|(path, id, original)| {
              let metadata = fs::metadata(&path).ok()?;
              if metadata.len() > MAX_FILE_BYTES {
                return None;
              }
              let (text, version) = seen.changed(&path, &metadata, original.as_ref(), || read_editor_text(&path).ok())?;
              Some((path, id, original, text, version))
            })
            .collect::<Vec<_>>();
          (seen, changes)
        });
        let (checked, changes) = work.await;
        seen = checked;
        if this
          .update_in(cx, |this, window, cx| {
            for (path, id, original, text, version) in changes {
              if this.files.get(&path).is_some_and(|file| !file.dirty && file.state.entity_id() == id && file.disk == original) {
                let cursor = this.files[&path].state.read(cx).cursor_position();
                this.install_text(&path, text, Some(version), window, cx);
                this.files[&path].state.update(cx, |state, cx| state.set_cursor_position(cursor, window, cx));
                cx.notify();
              }
            }
          })
          .is_err()
        {
          break;
        }
      }
    });
    Self {
      tabs: Tabs::default(),
      tab_preferences: None,
      side_column: false,
      tabs_above: false,
      empty_strip: false,
      maximizing: None,
      maximizes_first: false,
      bottom_terminal: false,
      strip_line: true,
      surfaces: None,
      group_add: None,
      file_status: Rc::default(),
      read_only,
      files: HashMap::new(),
      images: HashMap::new(),
      svg_source: std::collections::HashSet::new(),
      wrap_switched: std::collections::HashSet::new(),
      markdown_preview: std::collections::HashSet::new(),
      markdown_text: None,
      markdown_previews_opened: 0,
      structured_preview: HashMap::new(),
      history: None,
      saved: HashMap::new(),
      recent: Vec::new(),
      evicted: HashMap::new(),
      warmup: None,
      _warmup_task: warmup_task,
      _refresh_task: refresh_task,
      _git_watch: (!read_only).then(|| Self::watch_git_changes(cx)),
      git_operation: None,
      preview: None,
      preview_epoch: 0,
      focus_handle: cx.focus_handle(),
      search_report: None,
      search_reveal: None,
      report_active: false,
      replacement_files: Default::default(),
      recovery: None,
      recovery_pending: HashSet::new(),
      _recovery_task: None,
      _checkpoint_task: None,
      recovery_loading: false,
      occurrences: None,
      trusted_language_root: None,
      language_hint_given: false,
      languages: HashMap::new(),
      language_restarts: HashMap::new(),
      applied_server_settings: Default::default(),
      servers: HashMap::new(),
      problems: HashMap::new(),
      sync_tasks: HashMap::new(),
      large_ok: HashSet::new(),
      root: None,
      editor_settings: HashMap::new(),
      config_overrides: HashMap::new(),
    }
  }

  /// Switches to another project's editor area: the tabs of the project being left are put away and come back with
  /// it; a project not seen before starts with none.
  pub fn switch_project(&mut self, from: Option<PathBuf>, to: Option<PathBuf>, cx: &mut Context<Self>) {
    self.set_root(to.clone(), cx);
    self.search_report = None;
    self.report_active = false;
    let current = std::mem::take(&mut self.tabs);
    if let Some(from) = from {
      self.saved.insert(from, current);
    }
    if let Some(tabs) = to.and_then(|to| self.saved.remove(&to)) {
      self.tabs = tabs;
    }
    self.announce(cx);
  }

  /// Resolve the project options used to initialize an editor buffer.
  pub(crate) fn editor_preferences(&self, path: &Path) -> ProjectEditorSettings {
    self.editor_settings.iter().filter(|(root, _)| path.starts_with(root)).max_by_key(|(root, _)| root.components().count()).map_or_else(
      ProjectEditorSettings::default,
      |(root, preferences)| match self.config_overrides.get(root) {
        Some(overrides) => overrides.apply(*preferences),
        None => *preferences,
      },
    )
  }

  /// Sets what the project's `settings.json` (in its config folder) says (nothing when the file is gone) and applies it to the files that are open.
  pub(crate) fn set_config_overrides(&mut self, root: PathBuf, overrides: ws_storage::EditorOverrides, cx: &mut Context<Self>) {
    if overrides.is_empty() {
      if self.config_overrides.remove(&root).is_none() {
        return;
      }
    } else if self.config_overrides.insert(root.clone(), overrides) == Some(overrides) {
      return;
    }
    for (path, file) in self.files.iter().filter(|(path, _)| path.starts_with(&root)) {
      file.state.update(cx, |state, cx| state.set_tab_size(project_tab_size(file.indentation.apply(self.editor_preferences(path))), cx));
    }
    cx.notify();
  }

  /// Update the settings for files belonging to the supplied project.
  pub(crate) fn set_editor_preferences(&mut self, root: PathBuf, preferences: ProjectEditorSettings, cx: &mut Context<Self>) {
    self.editor_settings.insert(root.clone(), preferences);
    for (path, file) in self.files.iter().filter(|(path, _)| path.starts_with(&root)) {
      file.state.update(cx, |state, cx| state.set_tab_size(project_tab_size(file.indentation.apply(self.editor_preferences(path))), cx));
    }
    cx.notify();
  }

  /// Drop cached settings when the project is removed.
  pub(crate) fn clear_editor_preferences(&mut self, root: &Path, cx: &mut Context<Self>) {
    self.editor_settings.remove(root);
    for (path, file) in self.files.iter().filter(|(path, _)| path.starts_with(root)) {
      file.state.update(cx, |state, cx| state.set_tab_size(project_tab_size(file.indentation.apply(self.editor_preferences(path))), cx));
    }
    cx.notify();
  }

  /// Lets go of what a removed project had open: its remembered tabs and the buffers only they used. Text that was not saved
  /// stays, with its tab, so that adding the project again brings it back.
  pub(crate) fn release_project(&mut self, root: &Path, cx: &mut Context<Self>) {
    // A folder inside another project shares files with it; what a remaining tab shows is not the removed project's to drop.
    let shown: std::collections::HashSet<&PathBuf> =
      self.tabs.items.iter().chain(self.saved.iter().filter(|(project, _)| project.as_path() != root).flat_map(|(_, tabs)| &tabs.items)).collect();
    let closed = self.saved.get(root).into_iter().flat_map(|tabs| &tabs.items);
    // Files whose tab was closed earlier are still cached, so the buffers are searched as well as the tabs.
    let released: std::collections::HashSet<PathBuf> = self
      .files
      .keys()
      .filter(|path| path.starts_with(root))
      .chain(closed)
      .filter(|path| !shown.contains(path) && !self.is_dirty(path))
      .cloned()
      .collect();
    for path in &released {
      self.forget(path, cx);
      self.evicted.remove(path);
      self.wrap_switched.remove(path);
      self.markdown_preview.remove(path);
      self.structured_preview.remove(path);
    }
    if self.saved.get(root).is_some_and(|tabs| tabs.items.is_empty()) {
      self.saved.remove(root);
    }
  }

  /// How many file buffers this group holds, and for how many projects that are not shown it remembers tabs.
  pub(crate) fn held(&self) -> (usize, usize) {
    (self.files.len(), self.saved.len())
  }

  /// Whether a file inside `root` has unsaved changes.
  pub fn has_unsaved_under(&self, root: &Path) -> bool {
    self.files.iter().any(|(path, file)| file.dirty && path.starts_with(root))
  }

  /// Return the current file unless a non-file view is active.
  pub fn active_file(&self) -> Option<&Path> {
    self.tabs.current().filter(|_| !self.report_active).map(PathBuf::as_path)
  }

  /// The file shown, the line of its cursor counted from 0 and the text as it stands in the editor.
  pub(crate) fn cursor_context(&self, cx: &App) -> Option<(PathBuf, usize, String)> {
    let path = self.active_file()?.to_path_buf();
    let state = self.files.get(&path)?.state.read(cx);
    Some((path, state.cursor_position().line as usize, state.value().to_string()))
  }

  /// Tells the others what is shown and redraws.
  fn announce(&mut self, cx: &mut Context<Self>) {
    let shown = match self.active_file() {
      Some(path) => ActiveTab::File(path.to_path_buf()),
      None => ActiveTab::Nothing,
    };
    cx.emit(shown);
    cx.notify();
  }

  /// Tells the panel which project is open, so the path above the text starts below the project's folder.
  pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
    if self.root != root {
      self.disable_language_servers(cx);
    }
    self.root = root;
  }

  /// Update tab decorations from the same status snapshot the Explorer uses.
  pub(crate) fn set_file_status(&mut self, status: Rc<HashMap<PathBuf, ws_git::ChangeKind>>, cx: &mut Context<Self>) {
    self.file_status = status;
    cx.notify();
  }

  /// Shows another tab.
  fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
    if index < self.tabs.items.len() {
      self.report_active = false;
      self.tabs.active = index;
      self.tabs.close_order.reset();
      if let Some(path) = self.tabs.current().cloned() {
        self.touch(&path);
      }
      self.announce(cx);
    }
  }

  /// The close shortcut: the shown tab first, then the others from the last to the first. Returns false when no tab is open.
  pub fn close_by_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if self.report_active {
      self.close_report(cx);
      return true;
    }
    let Some(index) = self.tabs.close_order.next(self.tabs.items.len(), self.tabs.active) else { return false };
    self.close_tab(index, window, cx);
    true
  }

  /// Closes a tab. A file with unsaved text first asks, in the system's own alert, whether to save it; saved files close at once.
  fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(path) = self.tabs.items.get(index).cloned() else { return };
    if !self.is_dirty(&path) {
      self.remove_tab(index);
      self.announce(cx);
      return;
    }
    // Show the tab being asked about, so the alert refers to what is on screen.
    self.activate(index, cx);
    let name = display_name(&path);
    let answer = window.prompt(
      PromptLevel::Warning,
      &trf("editorWantSave", &[&name]),
      Some(tr("editorChangesLostIf")),
      &[tr("commonSave"), tr("editorDontSave"), tr("commonCancel")],
      cx,
    );
    // The answer arrives later; the tab is found again by path because the list may have changed meanwhile.
    cx.spawn_in(window, async move |this, cx| {
      let Ok(choice) = answer.await else { return };
      let _ = this.update_in(cx, |this, window, cx| match choice {
        0 => {
          // Save through the shared command (it handles formatting and conflicts), then close: the buffer stays in memory until the write ends.
          window.focus(&this.focus_handle, cx);
          // The command reads and updates this editor, so it runs once this update has ended: inside it the app would abort. The tab
          // goes after the command, which takes the text it writes.
          let (editor, focus) = (cx.entity(), this.focus_handle.clone());
          window.defer(cx, move |window, cx| {
            focus.dispatch_action(&crate::SaveFile, window, cx);
            editor.update(cx, |this, cx| {
              if let Some(index) = this.tabs.items.iter().position(|open| *open == path) {
                this.remove_tab(index);
                this.announce(cx);
              }
            });
          });
        }
        // Throw the unsaved text away together with the tab.
        1 => this.forget(&path, cx),
        // Cancel keeps everything as it was.
        _ => {}
      });
    })
    .detach();
  }

  /// Remove the tab and update its retained buffer and preview state.
  fn remove_tab(&mut self, index: usize) {
    if let Some(path) = self.tabs.items.get(index) {
      self.images.remove(path);
      self.svg_source.remove(path);
      self.markdown_preview.remove(path);
    }
    self.tabs.remove(index);
  }

  /// Find the tab indices affected by a tab close command.
  fn matching_tabs(&self, command: TabCommand, target: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
    self.tabs.items.iter().enumerate().filter_map(move |(index, path)| {
      if command == TabCommand::Close {
        return (index == target).then_some(index);
      }
      if self.tabs.pinned.contains(path) {
        return None;
      }
      let close = match command {
        TabCommand::CloseOthers => index != target,
        TabCommand::CloseToRight => index > target,
        TabCommand::CloseSaved => !self.is_dirty(path),
        TabCommand::CloseAll => true,
        _ => false,
      };
      close.then_some(index)
    })
  }

  /// Decide whether the current close action also dismisses the search report.
  fn closes_search_report(&self, command: TabCommand) -> bool {
    self.search_report.is_some() && matches!(command, TabCommand::CloseOthers | TabCommand::CloseToRight | TabCommand::CloseAll)
  }

  /// Apply the command to the path identified in the tab menu.
  fn run_tab_action(&mut self, action: &EditorTabAction, window: &mut Window, cx: &mut Context<Self>) {
    let EditorTabAction(command, path) = action;
    let Some(index) = self.tabs.items.iter().position(|open| open == path) else { return };
    match command {
      TabCommand::KeepOpen => self.tabs.keep_open(path),
      TabCommand::Pin => {
        self.tabs.keep_open(path);
        self.tabs.pinned.insert(path.clone());
      }
      TabCommand::Unpin => {
        self.tabs.pinned.remove(path);
      }
      // A single close may ask about unsaved text first.
      TabCommand::Close => {
        self.close_tab(index, window, cx);
        return;
      }
      _ => {
        self.close_matching_tabs(*command, index);
        if *command == TabCommand::CloseOthers {
          if let Some(index) = self.tabs.items.iter().position(|open| open == path) {
            self.tabs.active = index;
          }
        }
      }
    }
    self.announce(cx);
  }
}

/// Convert project indentation settings to GPUI Kit's tab size.
fn project_tab_size(settings: ProjectEditorSettings) -> TabSize {
  TabSize { tab_size: settings.tab_size, hard_tabs: settings.hard_tabs }
}

/// The project's editor settings for one file, with what EditorConfig says about it on top. It reads the disk.
pub(crate) fn indented(path: &Path, settings: ProjectEditorSettings) -> ProjectEditorSettings {
  FileIndentation::read(path).apply(settings)
}

/// Read a file and return the disk version that later saves must check.
pub(crate) fn read_editor_text(path: &Path) -> io::Result<(String, FileVersion)> {
  let target = path.canonicalize()?;
  if !fs::metadata(&target)?.is_file() {
    return Err(io::Error::new(io::ErrorKind::InvalidInput, tr("commonDestinationNot")));
  }
  let mut text = String::new();
  fs::File::open(&target)?.take(MAX_DEFINITION_FILE_BYTES + 1).read_to_string(&mut text)?;
  if text.len() as u64 > MAX_DEFINITION_FILE_BYTES {
    return Err(io::Error::other(tr("editorDiskFileTooLarge")));
  }
  let version = FileVersion::from_contents(&target, text.as_bytes());
  Ok((text, version))
}

/// Choose the short file label used by tabs and failure messages.
fn display_name(path: &Path) -> String {
  path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// What is said in the row under the file in front; line and column count from 1.
pub(crate) struct FileFacts {
  pub line: u32,
  pub column: u32,
  /// How many lines the file has; the break that ends the last one starts no line of its own.
  pub lines: usize,
  pub crlf: bool,
}

impl EditorPanel {
  /// The facts of the file in front; `None` when the tab is not a text file.
  pub(crate) fn file_facts(&self, cx: &App) -> Option<FileFacts> {
    let path = self.active_file()?;
    let file = self.files.get(path)?;
    let cursor = file.state.read(cx).cursor_position();
    let settings = self.editor_preferences(path);
    // Imported here, so that it does not reach the modules below that import it themselves.
    use gpui_kit::base::input::RopeExt as _;
    let text = file.state.read(cx).text();
    let lines = text.lines_len();
    let ended = lines > 1 && text.slice_line(lines - 1).len() == 0;
    Some(FileFacts {
      line: cursor.line + 1,
      column: cursor.character + 1,
      lines: lines - usize::from(ended),
      crlf: settings.line_endings.crlf(file.crlf),
    })
  }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}

impl BasePanel for EditorPanel {
  fn panel_name(&self) -> &'static str {
    "editor"
  }

  fn closable(&self, _: &App) -> bool {
    false
  }
}

impl EditorPanel {
  /// The tab strip on its own, for a view that does not draw the panel. It answers the tabs' commands as the panel does.
  pub(crate) fn detached_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
    div().track_focus(&self.focus_handle).on_action(cx.listener(Self::run_tab_action)).child(self.render_tabs(cx)).into_any_element()
  }

  /// The tab strip for the window's own row while the panel is drawn: the panel keeps the focus and answers the tabs' commands.
  pub(crate) fn lifted_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
    self.render_tabs(cx).into_any_element()
  }

  /// Sets how the plus button of the second group's strip is built.
  pub(crate) fn set_group_add(&mut self, add: Option<Rc<dyn Fn() -> AnyElement>>) {
    self.group_add = add;
  }

  /// Shows the button that gives this group the whole area: `Some(maximized)`, or none with `None`.
  pub(crate) fn set_maximizing(&mut self, maximizing: Option<bool>) {
    self.maximizing = maximizing;
  }

  /// Makes the maximize button act for the first group of a split (`true`) or for the second (`false`).
  pub(crate) fn set_maximizes_first(&mut self, first: bool) {
    self.maximizes_first = first;
  }

  /// Tells the strip whether the lower terminal is shown.
  pub(crate) fn set_bottom_terminal(&mut self, shown: bool) {
    self.bottom_terminal = shown;
  }

  /// Makes the empty group offer surfaces: `Some(has_simulator)`, or `None` for the plain message.
  pub(crate) fn set_surfaces(&mut self, surfaces: Option<bool>) {
    self.surfaces = surfaces;
  }

  /// Chooses whether a line is drawn under the strip of tabs.
  pub(crate) fn set_strip_line(&mut self, line: bool) {
    self.strip_line = line;
  }

  /// Keeps the tab strip drawn while no file is open.
  pub(crate) fn set_empty_strip(&mut self, keep: bool) {
    self.empty_strip = keep;
  }

  /// Makes the strip as low as the headers beside it, for the group that is a column of the side panel.
  pub(crate) fn set_side_column(&mut self) {
    self.side_column = true;
  }

  /// Moves the tabs between the panel and the window's row.
  pub(crate) fn set_tabs_above(&mut self, above: bool, cx: &mut Context<Self>) {
    if self.tabs_above != above {
      self.tabs_above = above;
      cx.notify();
    }
  }
}

impl Panel for EditorPanel {
  fn zoom_control(&self, _: &App) -> Option<PanelControl> {
    Some(PanelControl::Both)
  }

  fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div().child(tr("commonEditor"))
  }

  /// The panel draws its own tabs (`render_tabs`).
  fn title_bar(&self, _: &App) -> bool {
    false
  }
}

/// Whether a file is formatted by the Markdown preview.
fn is_markdown(path: &Path) -> bool {
  path
    .extension()
    .and_then(|extension| extension.to_str())
    .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown"))
}
