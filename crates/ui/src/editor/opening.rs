//! Opening files in tabs: reading, previews, revealing positions and keeping the buffers within their budget.

use super::indentation::FileIndentation;
use super::line_highlighter::LineHighlighter;
use super::preview_types::{DecodedImage, ImagePreview, PreviewFormat};
use super::svg_preview::SvgPreview;
use super::{
  display_name, folding, git_changes, project_tab_size, read_editor_text, selection_matches, BufferEdited, EditorPanel, ReadyFile,
  MAX_DEFINITION_FILE_BYTES, MAX_FILE_BYTES, MAX_MODEL_BYTES, PREFETCH_MAX_BYTES, PREVIEW_TIME,
};
use crate::editor_budget::{may_evict, over_budget};
use crate::minimap::Minimap;
use crate::model_viewer::{load_model, LoadedModels, ModelViewer};
use crate::sticky_scroll::StickyScroll;
use crate::strings::{tr, trf};
use crate::structured_view::HexView;
use crate::syntax::language_for;
use gpui_kit::{
  component::{
    input::{EditorState, InputEvent},
    WindowExt as _,
  },
  *,
};
use std::{fs, path::Path, path::PathBuf, rc::Rc, sync::Arc};
use ws_index::highlight::{Highlights, Language};
use ws_storage::FileVersion;

impl EditorPanel {
  /// Opens a text editor or image preview in a file tab.
  pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    self.open(path, false, window, cx)
  }

  /// Opens a file in the preview tab (a single click in the Explorer): it is replaced by the next preview.
  pub fn open_preview(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    self.open(path, true, window, cx)
  }

  /// Keeps the tab of `index` (a double click on it).
  pub(super) fn keep_tab_open(&mut self, index: usize, cx: &mut Context<Self>) {
    if let Some(path) = self.tabs.items.get(index).cloned() {
      self.tabs.keep_open(&path);
      cx.notify();
    }
  }

  /// Choose between text and a preview before making the requested tab active.
  pub(super) fn open(&mut self, path: PathBuf, preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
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
  pub(super) fn load_image(&mut self, path: PathBuf, format: PreviewFormat, cx: &mut Context<Self>) {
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
  pub(super) fn load_hex(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let input_path = path.clone();
    let work = cx.background_executor().spawn(async move { ws_index::structured::read_start(&input_path) });
    let key = path.clone();
    let task = cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        let preview = match result {
          Ok((bytes, size)) => ImagePreview::Hex(cx.new(|_| HexView::new(bytes, size))),
          Err(error) => ImagePreview::Failed(trf("commonReadFileFailed", &[&error]).into()),
        };
        this.images.insert(key, preview);
        cx.notify();
      });
    });
    self.images.insert(path, ImagePreview::Loading { _task: task });
  }

  /// Reads a GLB on a background thread and shows it in a viewer the mouse turns.
  pub(super) fn load_model(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let input_path = path.clone();
    let work = cx.background_executor().spawn(async move {
      let metadata = fs::metadata(&input_path).map_err(|error| error.to_string())?;
      if metadata.len() > MAX_MODEL_BYTES {
        return Err(tr("openingModelTooLarge").to_string());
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
  pub(super) fn show_svg_source(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
  pub(super) fn extend_selection_to_word(&mut self, path: &Path, event: &MouseDownEvent, cx: &mut Context<Self>) {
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
  pub(super) fn prepare(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    if self.files.contains_key(path) {
      return Ok(());
    }
    let metadata = fs::metadata(path).map_err(|error| trf("openingOpenFailed", &[&path.display(), &error]))?;
    let limit = if self.large_ok.contains(path) { MAX_DEFINITION_FILE_BYTES } else { MAX_FILE_BYTES };
    if metadata.len() > limit {
      return Err(trf("openingTooLargeOpen", &[&display_name(path)]));
    }
    let (text, version) = read_editor_text(path).map_err(|error| trf("commonReadFailed", &[&display_name(path), &error]))?;
    self.install_text(path, text, Some(version), window, cx);
    Ok(())
  }

  /// Build an editor buffer with file-specific highlighting, indentation, and subscriptions.
  pub(super) fn install_text(&mut self, path: &Path, text: String, disk: Option<FileVersion>, window: &mut Window, cx: &mut Context<Self>) {
    let language = language_for(path);
    let preferences = self.editor_preferences(path);
    let crlf = text.contains("\r\n");
    // Prose wraps and code does not, unless the user switched it for this file.
    let wrapped = (language == "markdown") != self.wrap_switched.contains(path);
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
      state.set_soft_wrap(wrapped, window, cx);
      // The editor's scrollbars (vertical, and horizontal for long lines) stay visible instead of fading out when the file is not scrolling.
      let editor = cx.entity().downgrade();
      state.set_scrollbar_renderer(Some(Rc::new(move |context, _, cx| folding::scrollbar(&editor, context, cx))));
      if let Some((language, highlights)) = highlights {
        state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(LineHighlighter { language, highlights: highlights.clone() }))), cx);
      }
      // Breakpoints and the line a debugger stands on.
      crate::debug_marks::decorate(&mut state, path, cx);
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
    // Kept to move breakpoints along with inserted and removed lines.
    let mut lines = super::breakpoints::line_count(&state, cx);
    let changes = cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::Change) {
        if let Some(state) = this.buffer_state(&owner) {
          super::breakpoints::follow_edit(&owner, &state, &mut lines, cx);
        }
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
    let title: SharedString = trf("openingSearchQuery", &[&query]).into();
    let editor = cx.new(|cx| EditorState::new(window, cx).default_value(text));
    self.search_report = Some((title, editor));
    self.report_active = true;
    self.announce(cx);
  }

  /// Dismiss the report so the current file becomes active again.
  pub(super) fn close_report(&mut self, cx: &mut Context<Self>) {
    self.search_report = None;
    self.report_active = false;
    self.announce(cx);
  }

  /// Marks a file as the most recently used.
  pub(super) fn touch(&mut self, path: &Path) {
    self.recent.retain(|other| other != path);
    self.recent.push(path.to_path_buf());
  }

  /// Drops the least recently used editors beyond the limit, never one of the shown project's tabs or one with unsaved changes.
  pub(super) fn evict(&mut self, installing: &Path, cx: &mut Context<Self>) {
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
  pub(super) fn restore_evicted(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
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
}
