//! The editor area: tabs of code editors.

use crate::close_order::CloseOrder;
use crate::components::strip;
use crate::disk_seen::SeenFiles;
use crate::editor_budget::{may_evict, over_budget};
use crate::find_bar::{FindBar, FindClosed};
use crate::line_comments::{self, CommentMode};
use crate::markdown_safety;
use crate::menu::MenuOnRightClick as _;
use crate::minimap::{line_styles, Minimap};
use crate::model_viewer::{load_model, LoadedModels, ModelViewer};
use crate::occurrences::{next_occurrence, word_at};
use crate::sticky_scroll::StickyScroll;
pub(crate) use crate::syntax::language_for;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  base::input::{FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope, TabSize},
  component::text::TextView,
  component::{
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelControl, PanelEvent},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    input::{Editor, EditorState, InputEvent},
    menu::PopupMenuItem,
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

mod definitions;
mod folding;
mod formatting;
pub(crate) mod git_changes;
mod indentation;
mod line_highlighter;
use line_highlighter::LineHighlighter;
mod preview_types;
use crate::structured_view::{HexView, StructuredView};
use preview_types::{DecodedImage, ImagePreview, PreviewFormat};
pub(crate) mod problems;
mod rename;
pub(crate) use rename::RenamePlan;
mod selection_matches;
mod semantic_colors;
mod tab_actions;
pub(crate) use problems::problem_origin;
mod recovery;
mod save;
mod svg_preview;
mod symbols;

pub(crate) use definitions::{LanguageHint, OpenLocation};
pub(crate) use save::SaveOutcome;

use indentation::FileIndentation;
use problems::ProjectLanguage;
use recovery::RecoveryWriter;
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
  minimap: Entity<Minimap>,
  /// The headers of the blocks around the first visible line, kept in sight above the text.
  sticky: Entity<StickyScroll>,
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

impl EventEmitter<ActiveTab> for EditorPanel {}

/// Owns one group of editor tabs, buffers, previews, and file-specific background work.
pub(crate) struct EditorPanel {
  tabs: Tabs,
  /// Profile settings for the main and split tab strips.
  tab_preferences: Option<crate::settings::Store>,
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
  /// The Markdown tabs that show their formatted text beside the source.
  markdown_preview: std::collections::HashSet<PathBuf>,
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
      markdown_preview: std::collections::HashSet::new(),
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

  /// The path of the open file, a folder per step, under the tabs.
  fn render_breadcrumb(&self, path: &Path, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let relative = self.root.as_deref().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(path);
    // The part of the path above the shown steps, so each step knows the whole path it stands for.
    let mut shown = path.ancestors().nth(relative.components().count()).map(Path::to_path_buf).unwrap_or_default();
    let parts: Vec<_> = relative.components().collect();
    let last = parts.len().saturating_sub(1);
    let mut row = gpui_kit::component::h_flex()
      .id("breadcrumb")
      .flex_none()
      .h_6()
      // The steps are buttons with a padding of their own; with it, the first icon stands under the icon of the first tab.
      .pl_3()
      .pr_4()
      .gap_1()
      .items_center()
      .overflow_hidden()
      .whitespace_nowrap()
      .text_size(crate::theme::FONT_SIZE_SM)
      .text_color(muted);
    for (index, part) in parts.into_iter().enumerate() {
      shown.push(part);
      if index > 0 {
        row = row.child(Icon::new(IconName::ChevronRight).size_3());
      }
      let target = shown.clone();
      let name = part.as_os_str().to_string_lossy().into_owned();
      let step = Button::new(SharedString::from(format!("breadcrumb:{}", target.display())))
        .ghost()
        .xsmall()
        .tooltip("Show in Explorer")
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(BreadcrumbClicked(target.clone()))));
      row = row.child(if index == last {
        step.child(gpui_kit::component::h_flex().gap_1().items_center().child(crate::file_icons::render(path, cx)).child(name))
      } else {
        step.label(name)
      });
    }
    row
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
      &format!("Do you want to save the changes you made to {name}?"),
      Some("Your changes will be lost if you don't save them."),
      &["Save", "Don't Save", "Cancel"],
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

  /// Opens a text editor or image preview in a file tab.
  pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    self.open(path, false, window, cx)
  }

  /// Opens a file in the preview tab (a single click in the Explorer): it is replaced by the next preview.
  pub fn open_preview(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    self.open(path, true, window, cx)
  }

  /// Keeps the tab of `index` (a double click on it).
  fn keep_tab_open(&mut self, index: usize, cx: &mut Context<Self>) {
    if let Some(path) = self.tabs.items.get(index).cloned() {
      self.tabs.keep_open(&path);
      cx.notify();
    }
  }

  /// Choose between text and a preview before making the requested tab active.
  fn open(&mut self, path: PathBuf, preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    if let Some(format) = PreviewFormat::for_path(&path) {
      if !self.images.contains_key(&path) {
        self.load_image(path.clone(), format, cx);
      }
    } else if self.images.contains_key(&path) || (!self.files.contains_key(&path) && ws_index::structured::is_binary_file(&path)) {
      if !self.images.contains_key(&path) {
        self.load_hex(path.clone(), cx);
      }
    } else {
      self.prepare(&path, window, cx)?;
      if let Some(file) = self.files.get_mut(&path) {
        file.painted = true;
      }
      self.touch(&path);
    }
    self.report_active = false;
    if preview && self.preview_editors_enabled(cx) {
      if let Some(replaced) = self.tabs.show_preview(path) {
        self.images.remove(&replaced);
        self.svg_source.remove(&replaced);
      }
    } else {
      self.tabs.show(path.clone(), |open| *open == path);
    }
    self.announce(cx);
    Ok(())
  }

  /// Decode an image off the interface thread and update this tab when the task completes.
  fn load_image(&mut self, path: PathBuf, format: PreviewFormat, cx: &mut Context<Self>) {
    if format == PreviewFormat::Glb {
      return self.load_model(path, cx);
    }
    let renderer = cx.svg_renderer();
    let source = self.files.get(&path).map(|file| file.state.read(cx).value().to_string());
    let input_path = path.clone();
    let work = cx.background_executor().spawn(async move { format.decode(&input_path, source, renderer) });
    let key = path.clone();
    let task = cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        let preview = match result {
          Ok(DecodedImage::Raster(image)) => ImagePreview::Ready(image),
          Ok(DecodedImage::Svg(document)) => ImagePreview::Svg(cx.new(|_| SvgPreview::new(document))),
          Err(error) => ImagePreview::Failed(error.into()),
        };
        this.images.insert(key, preview);
        cx.notify();
      });
    });
    self.images.insert(path, ImagePreview::Loading { _task: task });
  }

  /// Read the start of a binary file off the interface thread and show it in hexadecimal.
  fn load_hex(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let input_path = path.clone();
    let work = cx.background_executor().spawn(async move { ws_index::structured::read_start(&input_path) });
    let key = path.clone();
    let task = cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        let preview = match result {
          Ok((bytes, size)) => ImagePreview::Hex(cx.new(|_| HexView::new(bytes, size))),
          Err(error) => ImagePreview::Failed(format!("Could not read the file: {error}").into()),
        };
        this.images.insert(key, preview);
        cx.notify();
      });
    });
    self.images.insert(path, ImagePreview::Loading { _task: task });
  }

  /// Reads a GLB on a background thread and shows it in a viewer the mouse turns.
  fn load_model(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let input_path = path.clone();
    let work = cx.background_executor().spawn(async move {
      let metadata = fs::metadata(&input_path).map_err(|error| error.to_string())?;
      if metadata.len() > MAX_MODEL_BYTES {
        return Err("The model is too large to preview.".to_string());
      }
      load_model(fs::read(&input_path).map_err(|error| error.to_string())?)
    });
    let key = path.clone();
    let task = cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        let preview = match result {
          Ok(model) => ImagePreview::Model(cx.new(|_| ModelViewer::new(LoadedModels { original: None, current: Some(model) }))),
          Err(error) => ImagePreview::Failed(error.into()),
        };
        this.images.insert(key, preview);
        cx.notify();
      });
    });
    self.images.insert(path, ImagePreview::Loading { _task: task });
  }

  /// Prepare the editable SVG buffer and switch its tab to source.
  fn show_svg_source(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if let Err(message) = self.prepare(path, window, cx) {
      window.push_notification(crate::failure(message), cx);
      return false;
    }
    self.svg_source.insert(path.to_path_buf());
    cx.notify();
    true
  }

  /// After the editor handled a Shift+click, grows the selection to the edge of the word under the pointer. The editor itself extends
  /// to the exact character, which would cut the clicked word in two. Alt keeps its own meaning (cursors and block selection), and
  /// presses that are part of a double or triple click are the editor's own word and line selection.
  fn extend_selection_to_word(&mut self, path: &Path, event: &MouseDownEvent, cx: &mut Context<Self>) {
    if !event.modifiers.shift || event.modifiers.alt || event.click_count != 1 {
      return;
    }
    let Some(file) = self.files.get(path) else { return };
    let state = file.state.clone();
    let (selection, reversed) = {
      let state = state.read(cx);
      (state.selected_range(), state.is_selection_reversed())
    };
    let Some(extended) = crate::word_select::extend_to_word(state.read(cx).text(), selection, reversed) else { return };
    // The same direction is kept, so the end that follows the keyboard is the one that was clicked.
    state.update(cx, |state, cx| state.set_selected_range_with_direction(extended, reversed, cx));
  }

  /// Move an open text buffer to a requested line and column.
  pub fn reveal_position(&mut self, path: &Path, line: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
    if PreviewFormat::for_path(path) == Some(PreviewFormat::Svg) && !self.show_svg_source(path, window, cx) {
      return;
    }
    if let Some(file) = self.files.get(path) {
      file.state.update(cx, |state, cx| {
        state.set_cursor_position(gpui_kit::component::input::Position { line: line as u32, character: column as u32 }, window, cx);
      });
    }
  }

  /// Select a search match and retain its caret for centering after layout.
  pub fn reveal_search_match(&mut self, path: &Path, line: usize, columns: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
    use gpui_kit::base::input::Position;

    self.search_reveal = None;
    if self.active_file() != Some(path) {
      return;
    }
    // Search results in SVG files point to source text, even when the tab initially opens as an image.
    if PreviewFormat::for_path(path) == Some(PreviewFormat::Svg) && !self.show_svg_source(path, window, cx) {
      return;
    }
    let position = |column| Position::new(line as u32, column as u32);
    self.reveal_range(path, position(columns.start), position(columns.end), window, cx);
    if let Some(file) = self.files.get(path) {
      self.search_reveal = Some((file.state.entity_id(), file.state.read(cx).cursor()));
      self.focus_document(window, cx);
      cx.notify();
    }
  }

  /// Gets a file ready for opening while the pointer rests on it: reads it and draws its editor out of sight,
  /// which is when the highlighting happens, so the click only has to show it. Errors are ignored: opening the
  /// file for real reports them.
  pub fn prefetch(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    if PreviewFormat::for_path(path).is_some() || fs::metadata(path).map_or(true, |metadata| metadata.len() > PREFETCH_MAX_BYTES) {
      return;
    }
    if self.prepare(path, window, cx).is_err() {
      return;
    }
    let Some(file) = self.files.get_mut(path).filter(|file| !file.painted) else { return };
    file.painted = true;
    self.preview = Some(file.state.clone());
    self.preview_epoch += 1;
    let epoch = self.preview_epoch;
    cx.notify();
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PREVIEW_TIME).await;
      let _ = this.update(cx, |this, cx| {
        if this.preview_epoch == epoch {
          this.preview = None;
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Load an eligible file once before creating its editor state.
  fn prepare(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    if self.files.contains_key(path) {
      return Ok(());
    }
    let metadata = fs::metadata(path).map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    let limit = if self.large_ok.contains(path) { MAX_DEFINITION_FILE_BYTES } else { MAX_FILE_BYTES };
    if metadata.len() > limit {
      return Err(format!("{} is too large to open here.", display_name(path)));
    }
    let (text, version) = read_editor_text(path).map_err(|error| format!("Could not read {}: {error}", display_name(path)))?;
    self.install_text(path, text, Some(version), window, cx);
    Ok(())
  }

  /// Build an editor buffer with file-specific highlighting, indentation, and subscriptions.
  fn install_text(&mut self, path: &Path, text: String, disk: Option<FileVersion>, window: &mut Window, cx: &mut Context<Self>) {
    let language = language_for(path);
    let preferences = self.editor_preferences(path);
    let crlf = text.contains("\r\n");
    let bytes = text.len();
    // The colors of a line-based language are worked out here, before the editor exists, and the editor only reads them.
    let highlights = Language::from_name(language).map(|language| (language, Arc::new(Highlights::compute(language, &text))));
    let state = cx.new(|cx| {
      let mut state = EditorState::new(window, cx)
        .language(language)
        .line_number(true)
        .gutter_decorations_width(window.rem_size() / 4.)
        .tab_size(project_tab_size(preferences))
        .default_value(text);
      // Code scrolls sideways when a line is long, as on GitHub; prose (Markdown) wraps at the edge of the editor.
      state.set_soft_wrap(language == "markdown", window, cx);
      // The editor's scrollbars (vertical, and horizontal for long lines) stay visible instead of fading out when the file is not scrolling.
      let editor = cx.entity().downgrade();
      state.set_scrollbar_renderer(Some(Rc::new(move |context, _, cx| folding::scrollbar(&editor, context, cx))));
      if let Some((language, highlights)) = highlights {
        state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(LineHighlighter { language, highlights: highlights.clone() }))), cx);
      }
      state
    });
    // Keep folded regions on the reference fill as the application appearance changes.
    let git = state.update(cx, |state, cx| {
      state.set_fold_background(Some(crate::theme::colors(cx).editor_fold), cx);
      // The Kit positions this clickable marker at the end of the folded opening line.
      state.set_fold_placeholder_renderer(
        Some(Rc::new(|row| div().px_1().child(gpui_kit::component::label::Label::new("…").id(("fold-marker", row)).text_xs()).into_any_element())),
        cx,
      );
      git_changes::GitChanges::new(state, cx)
    });
    let theme_path = path.to_path_buf();
    let theme = cx.observe_global::<gpui_kit::component::Theme>(move |panel, cx| {
      // Update overlays from the panel so a decoration collection can update its editor entity.
      if let Some(file) = panel.files.get(&theme_path) {
        file.state.update(cx, |state, cx| state.set_fold_background(Some(crate::theme::colors(cx).editor_fold), cx));
        if let Some(semantic) = &file.semantic {
          semantic.theme_changed(&file.state.read(cx).text().clone(), cx);
        }
      }
    });
    let owner = path.to_path_buf();
    let changes = cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::Change) {
        if let Some(file) = this.files.get_mut(&owner) {
          file.dirty = true;
          file.git.clear_blame();
          this.tabs.keep_open(&owner);
          if this.recovery.is_some() {
            this.recovery_pending.insert(owner.clone());
          }
          this.schedule_problem_sync(&owner, window, cx);
          this.schedule_symbols(&owner, cx);
          // Preview buffers share the editor machinery but must never schedule writes.
          if !this.read_only {
            cx.emit(BufferEdited(owner.clone()));
          }
          cx.notify();
        }
      }
    });
    let cursor = selection_matches::observe(&state, cx);
    let jsx_folds = matches!(language, "tsx" | "javascript").then(|| folding::observe_jsx(&state, path.to_path_buf(), cx));
    let minimap = cx.new(|cx| Minimap::new(state.clone(), language, cx));
    let sticky = cx.new(|cx| StickyScroll::new(state.clone(), cx));
    let config_path = path.to_path_buf();
    let state_id = state.entity_id();
    let indentation_task = cx.spawn(async move |this, cx| {
      let path = config_path.clone();
      let indentation = cx.background_executor().spawn(async move { FileIndentation::read(&path) }).await;
      let _ = this.update(cx, |this, cx| {
        let preferences = this.editor_preferences(&config_path);
        let Some(file) = this.files.get_mut(&config_path).filter(|file| file.state.entity_id() == state_id) else { return };
        file.state.update(cx, |state, cx| state.set_tab_size(project_tab_size(indentation.apply(preferences)), cx));
        file.indentation = indentation;
        cx.notify();
      });
    });
    self.files.insert(
      path.to_path_buf(),
      ReadyFile {
        state,
        indentation: FileIndentation::default(),
        _indentation_task: indentation_task,
        symbols: Arc::from([]),
        _symbol_task: None,
        jsx_closers: Vec::new(),
        _jsx_folds: jsx_folds,
        _theme: theme,
        semantic: None,
        minimap,
        sticky,
        git,
        git_preview: None,
        dirty: false,
        bytes,
        painted: false,
        crlf,
        disk,
        _changes: changes,
        _cursor: cursor,
        find: None,
      },
    );
    self.touch(path);
    self.evicted.remove(path);
    self.evict(path, cx);
    self.sync_problems(path, window, cx);
    self.schedule_symbols(path, cx);
    if let Some(state) = self.files.get(path).map(|file| file.state.clone()) {
      self.enable_language_features(path, &state, cx);
    }
  }

  /// Prevent editor writes to files while a project replacement is being applied.
  pub fn lock_replacement_files(&mut self, paths: impl IntoIterator<Item = PathBuf>, cx: &mut Context<Self>) {
    self.replacement_files = paths.into_iter().collect();
    cx.notify();
  }

  /// Bring an open editor buffer in sync with a completed project replacement.
  pub fn update_replaced_text(&mut self, path: &Path, text: &str, window: &mut Window, cx: &mut Context<Self>) {
    if self.files.contains_key(path) && !self.is_dirty(path) {
      let version = FileVersion::from_contents(path, text.as_bytes());
      self.install_text(path, text.to_owned(), Some(version), window, cx);
      cx.notify();
    }
    if let Some(format) = PreviewFormat::for_path(path).filter(|_| self.images.contains_key(path)) {
      self.load_image(path.to_path_buf(), format, cx);
    }
  }

  /// Show the project search report in a read-only editor view.
  pub fn show_search_report(&mut self, query: &str, text: String, window: &mut Window, cx: &mut Context<Self>) {
    let title: SharedString = format!("Search: {query}").into();
    let editor = cx.new(|cx| EditorState::new(window, cx).default_value(text));
    self.search_report = Some((title, editor));
    self.report_active = true;
    self.announce(cx);
  }

  /// Dismiss the report so the current file becomes active again.
  fn close_report(&mut self, cx: &mut Context<Self>) {
    self.search_report = None;
    self.report_active = false;
    self.announce(cx);
  }

  /// Marks a file as the most recently used.
  fn touch(&mut self, path: &Path) {
    self.recent.retain(|other| other != path);
    self.recent.push(path.to_path_buf());
  }

  /// Drops the least recently used editors beyond the limit, never one of the shown project's tabs or one with unsaved changes.
  fn evict(&mut self, installing: &Path, cx: &mut Context<Self>) {
    let mut index = 0;
    // The budget is a count of files and their total text; both are measured again after every drop.
    let mut bytes: usize = self.files.values().map(|file| file.bytes).sum();
    while over_budget(self.files.len(), bytes) && index < self.recent.len() {
      let path = self.recent[index].clone();
      let dirty = self.files.get(&path).is_some_and(|file| file.dirty);
      if !may_evict(path == installing, self.tabs.items.contains(&path), dirty) {
        index += 1;
        continue;
      }
      if let Some(dropped) = self.files.remove(&path) {
        bytes -= dropped.bytes;
        // A tab of another project is read again when it is shown: keep its place.
        if self.saved.values().any(|tabs| tabs.items.contains(&path)) {
          self.evicted.insert(path.clone(), dropped.state.read(cx).cursor_position());
        }
      }
      self.release_problems(&path);
      self.recent.remove(index);
    }
  }

  /// Read an evicted file again for the tab that is now shown. A file that can no longer be read loses its tab.
  fn restore_evicted(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(cursor) = self.evicted.remove(&path) else { return };
    match self.prepare(&path, window, cx) {
      Ok(()) => {
        if let Some(file) = self.files.get_mut(&path) {
          file.painted = true;
          file.state.update(cx, |state, cx| state.set_cursor_position(cursor, window, cx));
        }
        self.touch(&path);
      }
      Err(error) => {
        if let Some(index) = self.tabs.items.iter().position(|open| *open == path) {
          self.tabs.remove(index);
          self.tabs.close_order.reset();
        }
        window.push_notification(crate::failure(error), cx);
      }
    }
    self.announce(cx);
  }

  /// Drops what the editor remembers about a file whose changes were thrown away: its text (also unsaved edits), and
  /// its tab.
  pub fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
    if self.files.remove(path).is_some_and(|file| file.dirty) && self.recovery.is_some() {
      self.recovery_pending.insert(path.to_path_buf());
    }
    self.release_problems(path);
    self.images.remove(path);
    self.svg_source.remove(path);
    for tabs in self.saved.values_mut() {
      if let Some(index) = tabs.items.iter().position(|open| open == path) {
        tabs.remove(index);
        tabs.close_order.reset();
      }
    }
    self.recent.retain(|recent| recent != path);
    if let Some(index) = self.tabs.items.iter().position(|open| open == path) {
      self.tabs.remove(index);
      self.tabs.close_order.reset();
    }
    self.announce(cx);
  }

  /// Comments out or in the lines the selection touches in the open file's editor. Does nothing (and says so) unless that editor
  /// has the focus, and for a language without comments says so by returning an error.
  pub fn comment_lines(&mut self, mode: CommentMode, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return Ok(false) };
    let Some(file) = self.files.get(&path) else { return Ok(false) };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) {
      return Ok(false);
    }
    let Some(markers) = line_comments::markers(language_for(&path)) else {
      return Err(format!("{} has no line comments.", language_label(&path)));
    };
    let text = state.read(cx).value().to_string();
    let selection = state.read(cx).selected_range();
    let Some(edit) = line_comments::edit(&text, selection, markers, mode) else { return Ok(true) };
    state.update(cx, |state, cx| {
      state.set_selected_range(edit.range.clone(), cx);
      state.replace(edit.text.clone(), window, cx);
      state.set_selected_range(edit.range.start + (edit.selection.start - edit.range.start)..edit.selection.end, cx);
    });
    Ok(true)
  }

  /// Toggle a block comment around the active selection, keeping the change undoable as one step.
  pub(crate) fn toggle_block_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return Ok(()) };
    let Some(file) = self.files.get(path) else { return Ok(()) };
    file.state.update(cx, |state, cx| {
      // Apply the command only when its editable document owns the focus.
      if !state.is_editable() || !state.focus_handle(cx).contains_focused(window, cx) {
        return Ok(());
      }
      let markers = line_comments::block_markers(language_for(path)).ok_or_else(|| format!("{} has no block comments.", language_label(path)))?;
      let edit = line_comments::block_edit(&state.text().to_string(), state.selected_range(), markers)?;
      let reversed = state.is_selection_reversed();
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range_with_direction(edit.selection, reversed, cx);
      Ok(())
    })
  }

  /// Apply an atomic logical-line edit to the focused document and restore the active selection.
  pub(crate) fn edit_lines(&mut self, operation: crate::line_edits::Operation, window: &mut Window, cx: &mut Context<Self>) {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return };
    let Some(file) = self.files.get(path) else { return };
    let crlf = file.crlf;
    file.state.update(cx, |state, cx| {
      // Skip read-only tabs and other inputs, even when invoked from the command palette.
      if !state.is_editable() || !state.focus_handle(cx).contains_focused(window, cx) {
        return;
      }
      let reversed = state.is_selection_reversed();
      let Some(edit) = crate::line_edits::edit(state.text(), state.selected_range(), operation, crlf) else { return };
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range_with_direction(edit.selection, reversed, cx);
    });
  }

  /// Cut selected text with the Kit action, or remove the logical lines under collapsed carets.
  pub(crate) fn cut_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    use gpui_kit::base::input::RopeExt as _;

    let Some(path) = self.tabs.current().filter(|_| !self.report_active) else { return false };
    let Some(file) = self.files.get(path) else { return false };
    let crlf = file.crlf;
    file.state.update(cx, |state, cx| {
      // Leave regular selection cuts and read-only behavior to the focused Kit editor.
      if !state.is_editable() || !state.focus_handle(cx).is_focused(window) {
        return false;
      }
      let selections = state.selections();
      if selections.iter().any(|(range, _)| !range.is_empty()) {
        return false;
      }
      // With multiple carets, let the Kit merge overlapping line selections and cut them atomically.
      if selections.len() > 1 {
        let lines = selections
          .into_iter()
          .map(|(caret, _)| {
            let row = state.text().offset_to_point(caret.start).row;
            (state.text().line_start_offset(row)..state.text().line_start_offset(row + 1), false)
          })
          .collect();
        state.set_selections(lines, cx);
        return false;
      }
      // The deletion planner handles the final unterminated line, whose removal includes the previous separator.
      let caret = state.selected_range();
      let row = state.text().offset_to_point(caret.start).row;
      let line = state.text().line_start_offset(row)..state.text().line_start_offset(row + 1);
      let Some(edit) = crate::line_edits::edit(state.text(), caret, crate::line_edits::Operation::Delete, crlf) else { return true };
      let mut contents = state.text().slice(line).to_string();
      if !contents.ends_with('\n') {
        contents.push_str(if crlf { "\r\n" } else { "\n" });
      }
      cx.write_to_clipboard(ClipboardItem::new_string(contents));
      state.set_selected_range(edit.range, cx);
      state.replace(edit.text, window, cx);
      state.set_selected_range(edit.selection, cx);
      true
    })
  }

  /// Add Next Occurrence (⌘D): the first press selects the word at the cursor; each next press adds the next place the selected text
  /// occurs, wrapping around the file. Does nothing unless the file's editor has the focus.
  pub fn select_next_occurrence(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return false };
    let Some(file) = self.files.get(&path) else { return false };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) {
      return false;
    }
    let text = state.read(cx).value().to_string();
    let active = state.read(cx).selected_range();
    let run = self.occurrences.take().filter(|(owner, origin, _)| *owner == path && *origin == active && text.get(origin.clone()).is_some());
    let (origin, from) = match run {
      Some((_, origin, last_end)) => (origin, last_end),
      None if active.is_empty() => {
        if let Some(word) = word_at(&text, active.start) {
          state.update(cx, |state, cx| state.set_selected_range(word.clone(), cx));
          self.occurrences = Some((path, word.clone(), word.end));
        }
        return true;
      }
      None => (active.clone(), active.end),
    };
    let Some(found) = next_occurrence(&text, &text[origin.clone()], from) else { return true };
    state.update(cx, |state, cx| state.add_selection(found.clone(), cx));
    self.occurrences = Some((path, origin, found.end));
    true
  }

  /// Find (⌘F) and Replace (⌥⌘F): shows the find widget of the open file, with the selected text as the query. Does nothing unless
  /// the file's editor (or its widget) has the focus.
  pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(path) = self.tabs.current().filter(|_| !self.report_active).cloned() else { return false };
    let Some(file) = self.files.get_mut(&path) else { return false };
    let state = file.state.clone();
    if !state.read(cx).focus_handle(cx).contains_focused(window, cx) && !file.find.as_ref().is_some_and(|(bar, _)| bar.read(cx).is_visible()) {
      return false;
    }
    let bar = match &file.find {
      Some((bar, _)) => bar.clone(),
      None => {
        let bar = cx.new(|cx| FindBar::new(state.clone(), window, cx));
        let editor = state.clone();
        let closed = cx.subscribe_in(&bar, window, move |_, _, _: &FindClosed, window, cx| {
          window.focus(&editor.read(cx).focus_handle(cx), cx);
        });
        file.find = Some((bar.clone(), closed));
        bar
      }
    };
    bar.update(cx, |bar, cx| bar.open(replace, window, cx));
    cx.notify();
    true
  }

  /// The files and images that are open in this editor.
  pub fn open_paths(&self) -> Vec<PathBuf> {
    self.files.keys().chain(self.images.keys()).cloned().collect()
  }

  /// Tell callers whether the path has unsaved text in this group.
  pub fn is_dirty(&self, path: &Path) -> bool {
    self.files.get(path).is_some_and(|file| file.dirty)
  }

  /// Whether `path` or any open file below it has unsaved changes.
  pub fn is_dirty_under(&self, path: &Path) -> bool {
    self.files.iter().any(|(open, file)| file.dirty && open.starts_with(path))
  }

  /// Forgets `path` and every open file below it.
  pub fn forget_under(&mut self, path: &Path, cx: &mut Context<Self>) {
    let open: Vec<PathBuf> =
      self.files.keys().chain(self.images.keys()).chain(self.tabs.items.iter()).filter(|open| open.starts_with(path)).cloned().collect();
    for open in open {
      self.forget(&open, cx);
    }
    self.forget(path, cx);
  }
}

/// Convert project indentation settings to GPUI Kit's tab size.
fn project_tab_size(settings: ProjectEditorSettings) -> TabSize {
  TabSize { tab_size: settings.tab_size, hard_tabs: settings.hard_tabs }
}

/// Read a file and return the disk version that later saves must check.
pub(crate) fn read_editor_text(path: &Path) -> io::Result<(String, FileVersion)> {
  let target = path.canonicalize()?;
  if !fs::metadata(&target)?.is_file() {
    return Err(io::Error::new(io::ErrorKind::InvalidInput, "The destination is not a regular file."));
  }
  let mut text = String::new();
  fs::File::open(&target)?.take(MAX_DEFINITION_FILE_BYTES + 1).read_to_string(&mut text)?;
  if text.len() as u64 > MAX_DEFINITION_FILE_BYTES {
    return Err(io::Error::other("The disk file is too large to open in the editor."));
  }
  let version = FileVersion::from_contents(&target, text.as_bytes());
  Ok((text, version))
}

/// Choose the short file label used by tabs and failure messages.
fn display_name(path: &Path) -> String {
  path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// What is said at the end of the path row about the file in front; line and column count from 1.
pub(crate) struct FileFacts {
  pub line: u32,
  pub column: u32,
  pub tab_size: usize,
  pub hard_tabs: bool,
  pub crlf: bool,
  pub language: &'static str,
}

impl EditorPanel {
  /// The facts of the file in front; `None` when the tab is not a text file.
  pub(crate) fn file_facts(&self, cx: &App) -> Option<FileFacts> {
    let path = self.active_file()?;
    let file = self.files.get(path)?;
    let cursor = file.state.read(cx).cursor_position();
    let settings = self.editor_preferences(path);
    Some(FileFacts {
      line: cursor.line + 1,
      column: cursor.character + 1,
      tab_size: settings.tab_size,
      hard_tabs: settings.hard_tabs,
      crlf: settings.line_endings.crlf(file.crlf),
      language: language_label(path),
    })
  }
}

impl EditorPanel {
  /// How many errors and warnings the open files have, as a button that opens the list; nothing without any.
  fn render_problem_count(&self) -> Option<Button> {
    // Only a trusted project has a language server, so only it has problems.
    let root = self.trusted_language_root.clone()?;
    let (mut errors, mut warnings) = (0, 0);
    for problem in self.problems_under(&root).into_iter().flat_map(|file| file.problems) {
      match problem.severity {
        ws_language::Severity::Error => errors += 1,
        ws_language::Severity::Warning => warnings += 1,
        ws_language::Severity::Info | ws_language::Severity::Hint => {}
      }
    }
    (errors + warnings > 0).then(|| {
      Button::new("file-problems")
        .ghost()
        .xsmall()
        .cursor_pointer()
        .icon(IconName::TriangleAlert)
        .label(format!("{errors} · {warnings}"))
        .tooltip(format!("{errors} errors, {warnings} warnings"))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ToggleProblems), cx))
    })
  }

  /// The cursor, indentation, encoding, line endings and language of the file in front, at the right of the path above it.
  fn render_file_facts(&self, cx: &mut Context<Self>) -> Option<Div> {
    let facts = self.file_facts(cx)?;
    let indentation = format!("{}: {}", if facts.hard_tabs { "Tab Size" } else { "Spaces" }, facts.tab_size);
    Some(
      gpui_kit::component::h_flex()
        .flex_none()
        .h_6()
        .pr_3()
        .gap_3()
        .items_center()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        // Errors and warnings of the open files, only while there are some.
        .children(self.render_problem_count())
        .child(
          Button::new("file-position")
            .ghost()
            .xsmall()
            .cursor_pointer()
            .label(format!("Ln {}, Col {}", facts.line, facts.column))
            .tooltip("Go to line")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::GoToLine), cx)),
        )
        .child(indentation)
        .child("UTF-8")
        .child(if facts.crlf { "CRLF" } else { "LF" })
        .child(facts.language),
    )
  }
}

/// The name of a file's language as the path row shows it.
fn language_label(path: &Path) -> &'static str {
  if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("jsonc")) {
    return "JSON with Comments";
  }
  match language_for(path) {
    "rust" => "Rust",
    "rhai" => "Rhai",
    "toml" => "TOML",
    "json" => "JSON",
    "gitignore" => "Git Ignore",
    "dotenv" => "Environment",
    "log" => "Log",
    "dockerfile" => "Dockerfile",
    "markdown" => "Markdown",
    "typescript" => "TypeScript",
    "tsx" => "TypeScript JSX",
    "vue" => "Vue",
    "javascript" => "JavaScript",
    "html" => "HTML",
    "xml" => "XML",
    "css" => "CSS",
    "python" => "Python",
    "bash" => "Shell",
    "yaml" => "YAML",
    "swift" => "Swift",
    "kotlin" => "Kotlin",
    "go" => "Go",
    "c" => "C",
    "agda" => "Agda",
    "cpp" => "C++",
    "csharp" => "C#",
    "ejs" => "EJS",
    "erb" => "ERB",
    "haskell" => "Haskell",
    "java" => "Java",
    "jsdoc" => "JSDoc",
    "julia" => "Julia",
    "ocaml" | "ocaml_interface" => "OCaml",
    "php" => "PHP",
    "regex" => "Regular Expression",
    "ruby" => "Ruby",
    "scala" => "Scala",
    "verilog" => "Verilog",
    "wgsl" => "WGSL",
    _ => "Plain Text",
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

  /// Moves the tabs between the panel and the window's row.
  pub(crate) fn set_tabs_above(&mut self, above: bool, cx: &mut Context<Self>) {
    if self.tabs_above != above {
      self.tabs_above = above;
      cx.notify();
    }
  }

  /// The tab bar, drawn by the panel itself so the first tab sits at the edge of the pane.
  fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = crate::theme::colors(cx);
    let tabs = self.tabs.items.iter().enumerate().map(|(index, path)| {
      let panel = cx.entity().downgrade();
      let target = path.clone();
      let close_target = path.clone();
      let close_focus = self.focus_handle.clone();
      let focus = self.focus_handle.clone();
      let active = !self.report_active && index == self.tabs.active;
      // Unsaved edits are marked by the dot in the close control, not by the name.
      let dirty = self.is_dirty(path);
      // Files with the same name are told apart by their folders.
      let name = crate::labels::tab_name(path, self.tabs.items.iter().map(PathBuf::as_path));
      // Unsaved buffer edits keep their own dot. The name and letter reflect the file's Git status.
      let status = self.file_status.get(path).copied();
      let label = gpui_kit::component::h_flex()
        .gap_1()
        .when(self.tabs.preview.as_ref() == Some(path), |label| label.italic())
        .when(self.tabs.pinned.contains(path), |label| label.child(Icon::empty().path("icons/pin.svg").size_3()))
        .child(crate::file_icons::render(path, cx))
        .child(div().max_w_48().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.to_string()))
        .when_some(status, |label, kind| {
          label.text_color(crate::components::kind_color(kind, &palette)).child(div().text_size(crate::theme::FONT_SIZE_SM).child(kind.mark()))
        });
      let close = crate::components::tab_close(
        SharedString::from(format!("close-tab:{}", path.display())),
        dirty,
        active,
        move |_, window, cx| close_focus.dispatch_action(&EditorTabAction(TabCommand::Close, close_target.clone()), window, cx),
        cx,
      );
      self
        .editor_tab(SharedString::from(format!("editor-tab:{}", path.display())), label, active, close, cx)
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
          this.activate(index, cx);
          if event.click_count() >= 2 {
            this.keep_tab_open(index, cx);
          }
        }))
        .native_context_menu(
          move |menu, _, cx| {
            let Some(panel) = panel.upgrade() else { return menu };
            let panel = panel.read(cx);
            let Some(index) = panel.tabs.items.iter().position(|path| *path == target) else { return menu };
            let close = |label, command| {
              PopupMenuItem::new(label)
                .action(Box::new(EditorTabAction(command, target.clone())))
                .disabled(panel.matching_tabs(command, index).next().is_none() && !panel.closes_search_report(command))
            };
            let location = |label, command| PopupMenuItem::new(label).action(Box::new(FileLocation(command, target.clone())));
            let keep_open = PopupMenuItem::new("Keep Open")
              .action(Box::new(EditorTabAction(TabCommand::KeepOpen, target.clone())))
              .disabled(panel.tabs.preview.as_ref() != Some(&target));
            let (pin_label, pin_command) = if panel.tabs.pinned.contains(&target) { ("Unpin", TabCommand::Unpin) } else { ("Pin", TabCommand::Pin) };
            menu
              .action_context(focus.clone())
              .item(close("Close", TabCommand::Close))
              .item(close("Close Others", TabCommand::CloseOthers))
              .item(close("Close to the Right", TabCommand::CloseToRight))
              .item(close("Close Saved", TabCommand::CloseSaved))
              .item(close("Close All", TabCommand::CloseAll))
              .separator()
              .item(location("Copy Path", FileLocationCommand::CopyPath))
              .item(location("Copy Relative Path", FileLocationCommand::CopyRelativePath))
              .separator()
              .item(location(crate::components::REVEAL_LABEL, FileLocationCommand::RevealInFinder))
              .item(location("Reveal in Explorer View", FileLocationCommand::RevealInExplorer))
              .separator()
              .item(keep_open)
              .item(PopupMenuItem::new(pin_label).action(Box::new(EditorTabAction(pin_command, target.clone()))))
          },
          cx,
        )
    });
    let report = self.search_report.as_ref().map(|(title, _)| {
      let panel = cx.entity().downgrade();
      let close = crate::components::tab_close(
        "close-search-report",
        false,
        self.report_active,
        move |_, _, cx| {
          let _ = panel.update(cx, |this, cx| this.close_report(cx));
        },
        cx,
      );
      self.editor_tab("search-report-tab".into(), title.clone(), self.report_active, close, cx).on_click(cx.listener(|this, _, _, cx| {
        this.report_active = true;
        this.announce(cx);
      }))
    });
    // Scroll only the tab list so group controls remain available when many files are open.
    strip(cx)
      .when(!self.strip_line || self.tabs.items.is_empty(), |row| row.border_b_0())
      .child(
        gpui_kit::component::h_flex()
          .id("editor-tab-list")
          .flex_1()
          .min_w_0()
          .h_full()
          .gap_1()
          .items_center()
          .overflow_x_scroll()
          .children(tabs)
          .children(report)
          // The plus button of the pane ends the list of open files.
          .children(self.group_add.as_ref().map(|add| add())),
      )
      // The first group's buttons are in the window's title band; only the second group keeps its own, with its maximize button.
      .when(self.tab_preferences.is_some() && self.maximizing.is_some(), |bar| bar.child(self.tab_strip_actions()))
  }
}

impl Panel for EditorPanel {
  fn zoom_control(&self, _: &App) -> Option<PanelControl> {
    Some(PanelControl::Both)
  }

  fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div().child("Editor")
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

// The Markdown preview beside the source.
impl EditorPanel {
  /// The Markdown editor with the formatted text beside the source while the Preview switch is on. The switch itself goes on the breadcrumb row.
  fn with_markdown_preview(&self, path: PathBuf, source: AnyElement, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
    let shown = self.markdown_preview.contains(&path);
    let preview = self.files.get(&path).filter(|_| shown).map(|file| {
      let text = file.state.read(cx).text();
      if text.len() > markdown_safety::PREVIEW_LIMIT {
        let note = "This document is too large to preview (512 KB limit).";
        return Empty::new().size_full().header(EmptyHeader::new().title(EmptyTitle::new().child(note))).into_any_element();
      }
      let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
      TextView::markdown(SharedString::from(format!("markdown-preview-{}", path.display())), text.to_string())
        .selectable(true)
        .scrollable(true)
        // Images come only from the document's own folder; anything else is left unresolved rather than fetched.
        .image_source(move |uri| {
          let file = markdown_safety::local_image(&folder, uri.as_ref()).unwrap_or_default();
          ImageSource::Resource(Resource::Path(file.into()))
        })
        .on_link_click(|url, _, _, cx| {
          if markdown_safety::is_safe_link(url) {
            cx.open_url(url);
          }
        })
        .into_any_element()
    });
    let toggle = Button::new("toggle-markdown-preview").ghost().small().label(if shown { "Hide Preview" } else { "Preview" }).on_click(cx.listener(
      move |this, _, _, cx| {
        if !this.markdown_preview.remove(&path) {
          this.markdown_preview.insert(path.clone());
        }
        cx.notify();
      },
    ));
    let body = div()
      .flex()
      .size_full()
      .min_h_0()
      .child(div().flex_1().min_w_0().h_full().child(source))
      .children(preview.map(|preview| div().flex_1().min_w_0().h_full().border_l_1().border_color(cx.theme().border).p_3().child(preview)))
      .into_any_element();
    (body, toggle.into_any_element())
  }
}

impl Render for EditorPanel {
  /// Arrange the tab strip and choose the current file, report, or preview body.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    // The shown tab may belong to a file whose editor was dropped to save memory: read it after this frame.
    if let Some(path) = self.tabs.current().filter(|path| self.evicted.contains_key(*path)).cloned() {
      cx.defer_in(window, move |this, window, cx| this.restore_evicted(path, window, cx));
    }
    // The switch of a preview (Markdown, SVG, tree or table) sits at the end of the breadcrumb row, not on a row of its own.
    let mut toggle: Option<AnyElement> = None;
    let content = if let Some((_, editor)) = self.search_report.as_ref().filter(|_| self.report_active) {
      Editor::new(editor).readonly(true).appearance(false).bordered(false).size_full().into_any_element()
    } else {
      match self.tabs.current() {
        None if self.surfaces.is_some() => self.render_surfaces(cx).into_any_element(),
        None => Empty::new()
          .size_full()
          .header(
            EmptyHeader::new()
              .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::new(IconName::File)))
              .title(EmptyTitle::new().child("No file open"))
              .description(EmptyDescription::new().child("Choose a file in the Explorer.")),
          )
          .into_any_element(),
        Some(path) => {
          let show_source = self.svg_source.contains(path);
          let body = match self.images.get(path).filter(|_| !show_source) {
            Some(ImagePreview::Ready(image)) => {
              div().absolute().inset_4().child(img(image.clone()).size_full().min_w_0().min_h_0().object_fit(ObjectFit::Contain)).into_any_element()
            }
            Some(ImagePreview::Svg(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Model(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Hex(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Loading { .. }) => {
              Empty::new().size_full().header(EmptyHeader::new().title(EmptyTitle::new().child("Loading preview…"))).into_any_element()
            }
            Some(ImagePreview::Failed(error)) => Empty::new()
              .size_full()
              .header(
                EmptyHeader::new().title(EmptyTitle::new().child("Preview unavailable")).description(EmptyDescription::new().child(error.clone())),
              )
              .into_any_element(),
            None => self.files.get(path).map_or_else(
              || div().into_any_element(),
              |file| {
                let git_path = path.clone();
                div()
                  .flex()
                  .size_full()
                  .child(
                    div()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .relative()
                      .cursor_text()
                      .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                          this.open_gutter_change(&git_path, event.position, window, cx);
                          this.extend_selection_to_word(&git_path, event, cx);
                        }),
                      )
                      .child(
                        Editor::new(&file.state)
                          .readonly(self.read_only || self.git_operation.is_some() || self.replacement_files.contains(path))
                          .appearance(false)
                          .bordered(false)
                          .size_full(),
                      )
                      .when_some(self.search_reveal.filter(|(id, _)| *id == file.state.entity_id()), |container, request| {
                        let state = file.state.clone();
                        let panel = cx.entity().downgrade();
                        container.on_children_prepainted(move |_, window, cx| {
                          // Use the freshly laid-out caret so newly opened files, folds and wrapped rows use the actual viewport.
                          let Some(caret) = state.read(cx).prepaint_caret_geometry() else { return };
                          let delta = f64::from(f32::from(caret.input_bounds().center().y - caret.cursor_bounds().center().y));
                          let (state, panel) = (state.clone(), panel.clone());
                          window.defer(cx, move |_, cx| {
                            let _ = panel.update(cx, |panel, cx| {
                              if panel.search_reveal != Some(request) {
                                return;
                              }
                              panel.search_reveal = None;
                              if panel.active_file().and_then(|path| panel.files.get(path)).is_some_and(|file| file.state == state) {
                                state.update(cx, |state, cx| {
                                  if state.cursor() == request.1 {
                                    state.set_scroll_y_f64(state.scroll_y_f64() + delta, cx);
                                  }
                                });
                              }
                              cx.notify();
                            });
                          });
                        })
                      })
                      .children(
                        // Large-file mode and the setting both switch the headers off.
                        (self.sticky_scroll_enabled(cx) && crate::large_file::features_for(file.bytes as u64).sticky_scroll)
                          .then(|| file.sticky.clone()),
                      )
                      .children(self.inline_blame_annotation(path, cx))
                      .children(file.find.as_ref().map(|(bar, _)| bar.clone())),
                  )
                  // Large-file mode: a big file gets no minimap (see `large_file`); the profile can hide it for every file.
                  .children((!self.minimap_hidden(cx) && crate::large_file::features_for(file.bytes as u64).minimap).then(|| file.minimap.clone()))
                  .into_any_element()
              },
            ),
          };
          if PreviewFormat::for_path(path) == Some(PreviewFormat::Svg) {
            let path = path.clone();
            toggle = Some(
              Button::new("toggle-svg-preview")
                .ghost()
                .small()
                .label(if show_source { "Preview" } else { "Source" })
                .on_click(cx.listener(move |this, _, window, cx| {
                  if this.svg_source.remove(&path) {
                    this.load_image(path.clone(), PreviewFormat::Svg, cx);
                    cx.notify();
                  } else {
                    this.show_svg_source(&path, window, cx);
                  }
                }))
                .into_any_element(),
            );
            div().relative().size_full().child(body).into_any_element()
          } else if is_markdown(path) && self.files.contains_key(path) {
            let (view, switch) = self.with_markdown_preview(path.clone(), body, cx);
            toggle = Some(switch);
            view
          } else if let Some(format) = ws_index::structured::Format::for_path(path).filter(|_| self.files.contains_key(path)) {
            let (view, switch) = self.with_structured_preview(path.clone(), format, body, cx);
            toggle = Some(switch);
            view
          } else {
            body
          }
        }
      }
    };
    let active_editor = self.active_file().and_then(|path| self.files.get(path)).map(|file| &file.state);
    let hidden = self.preview.clone().filter(|state| Some(state) != active_editor).or_else(|| self.warmup.clone());
    let breadcrumb = self.tabs.current().filter(|_| !self.report_active).cloned().map(|path| {
      let controls = self.review_controls(&path, cx);
      gpui_kit::component::h_flex()
        .items_center()
        // A line under the row, like the one the tabs draw above it.
        .border_b_1()
        .border_color(crate::theme::colors(cx).border)
        .child(div().flex_1().min_w_0().child(self.render_breadcrumb(&path, cx)))
        .children(toggle.take().map(|switch| div().flex_none().px_2().child(switch)))
        .children(controls)
        .children(self.render_file_facts(cx))
    });
    let git_preview = self.active_file().map(Path::to_owned).and_then(|path| self.render_git_preview(&path, cx));
    let tabs = (!self.tabs_above && (self.empty_strip || !self.tabs.items.is_empty() || self.search_report.is_some())).then(|| self.render_tabs(cx));
    v_flex()
      .track_focus(&self.focus_handle)
      .key_context("EditorGroup")
      .on_action(cx.listener(Self::run_tab_action))
      .on_action(cx.listener(Self::close_all_editor_tabs))
      .on_action(cx.listener(Self::close_saved_editor_tabs))
      .on_action(cx.listener(Self::show_opened_editors))
      .on_action(cx.listener(Self::toggle_preview_editors))
      .relative()
      .size_full()
      .children(tabs)
      .children(breadcrumb)
      .children(git_preview)
      .child(div().relative().flex_1().min_h_0().child(content))
      .when_some(hidden, |this, state| {
        this.child(
          div()
            .id(("editor-preload", state.entity_id()))
            .absolute()
            .top_0()
            .left_0()
            .w(px(1.))
            .h(px(1.))
            .overflow_hidden()
            .opacity(0.)
            .child(Editor::new(&state)),
        )
      })
  }
}

// The tree and table views beside the source.
impl EditorPanel {
  /// The JSON, CSV or TSV editor with the tree or table beside the source while the view is on. The switch goes on the breadcrumb row.
  fn with_structured_preview(
    &self,
    path: PathBuf,
    format: ws_index::structured::Format,
    source: AnyElement,
    cx: &mut Context<Self>,
  ) -> (AnyElement, AnyElement) {
    let view = self.structured_preview.get(&path).cloned();
    let name = if format == ws_index::structured::Format::Json { "Tree" } else { "Table" };
    let label = if view.is_some() { format!("Hide {name}") } else { name.to_string() };
    let toggle = Button::new("toggle-structured-preview").ghost().small().label(label).on_click(cx.listener(move |this, _, _, cx| {
      if this.structured_preview.remove(&path).is_none() {
        if let Some(state) = this.buffer_state(&path) {
          this.structured_preview.insert(path.clone(), cx.new(|cx| StructuredView::new(state, format, cx)));
        }
      }
      cx.notify();
    }));
    let body = gpui_kit::component::h_flex()
      .size_full()
      .min_h_0()
      .items_stretch()
      .child(div().flex_1().min_w_0().relative().child(source))
      .children(view.map(|view| div().flex_1().min_w_0().border_l_1().border_color(cx.theme().border).child(view)))
      .into_any_element();
    (body, toggle.into_any_element())
  }
}
