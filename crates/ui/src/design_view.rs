//! The design canvas of a project: the boards of a `.design` file, drawn natively, to be looked at and changed by hand.
//! What an assistant writes into the file shows here by itself.

use crate::strings::{tr, trf};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    color_picker::{ColorPickerEvent, ColorPickerState},
    input::{InputEvent, InputState, TextareaState},
    notification::Notification,
    v_flex, ActiveTheme as _, Colorize as _, WindowExt as _,
  },
  *,
};
use serde_json::{json, Value};
use std::{
  cell::Cell,
  collections::{BTreeSet, HashMap},
  hash::{DefaultHasher, Hash as _, Hasher as _},
  path::{Path, PathBuf},
  rc::Rc,
  sync::Arc,
  time::{Duration, SystemTime},
};
use ws_design::{
  branches::{self, Merge, Side},
  frame,
  render::Renderer,
  Assets, Document, Frame, Target,
};
use ws_storage::{DesignChange, DesignHistory, DesignVersion};

/// The bar of tools, the bar of the selection and the menus.
mod bars;
/// The branches of the design: making, switching, merging and removing them.
mod branching;
/// Choosing several boards and pictures and saving them together.
mod download;
/// The earlier versions of the design, and saving its pictures.
mod files;
/// What the mouse does on the canvas.
mod pointer;

actions!(
  design,
  [
    // Takes the last change back.
    DesignUndo,
    // Makes the change that was taken back again.
    DesignRedo,
    // Removes the selected node or board.
    DesignDelete,
    // Copies the selected node or board beside itself.
    DesignDuplicate,
    // Leaves the text being written, then the selection, then the tool.
    DesignEscape,
  ]
);

/// The largest side a board is drawn with on screen; an export has the board's own size.
const LARGEST_DRAWING: f64 = 2400.;

/// How often the file is looked at for changes made elsewhere.
const WATCH: Duration = Duration::from_secs(1);

/// How long after a change the file is written.
const SAVE_AFTER: Duration = Duration::from_millis(300);

/// The number of changes that can be taken back.
const HISTORY: usize = 100;

/// What the canvas asks of the window.
pub enum DesignEvent {
  /// Words for the message to an assistant.
  Ask(String),
  /// The design shall be shown in a window of its own.
  Enlarge,
}

/// What a drag on the canvas does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
  Select,
  Hand,
  Text,
  Rectangle,
  Ellipse,
  Note,
  Frame,
  Pencil,
}

/// The part of the canvas in view: the canvas point at the top left corner, and the pixels a unit of the canvas takes.
#[derive(Clone, Copy)]
struct Camera {
  x: f64,
  y: f64,
  zoom: f64,
}

/// The picture of a board, and what it was made from.
struct Drawn {
  key: (u64, u32),
  image: Arc<RenderImage>,
}

/// The field a text is being written in.
struct Writing {
  target: Target,
  input: Entity<TextareaState>,
  /// Whether this writing has its step in the history already.
  remembered: bool,
  _changes: Subscription,
}

/// The design canvas of one project.
pub struct DesignView {
  /// The project, whose `designs` folder is shown.
  root: PathBuf,
  /// The designs of the project.
  files: Vec<PathBuf>,
  /// The design on screen.
  file: Option<PathBuf>,
  document: Option<Document>,
  /// Why the file cannot be shown.
  error: Option<SharedString>,
  /// The time the file had when it was last read or written here.
  modified: Option<SystemTime>,
  /// The page on screen.
  page: String,
  camera: Camera,
  /// Where the canvas is in the window, as it was last painted.
  area: Rc<Cell<Bounds<Pixels>>>,
  /// Whether the page has been fitted into the area since it was opened.
  fitted: bool,
  tool: Tool,
  selection: Option<Target>,
  /// The boards marked with the shift key, to be downloaded together.
  marked: BTreeSet<String>,
  drag: Option<pointer::Drag>,
  writing: Option<Writing>,
  undo: Vec<Value>,
  redo: Vec<Value>,
  /// The renderer, with the assets it was made from.
  renderer: Option<(Arc<Assets>, Arc<Renderer>)>,
  /// The earlier versions of designs.
  history: DesignHistory,
  /// The version being kept; each waits for the one before, so they are written in order.
  recording: Option<Task<()>>,
  /// Why the last version could not be kept.
  history_error: Option<SharedString>,
  /// What the change that waits to be written was made by.
  change: DesignChange,
  pictures: HashMap<String, Drawn>,
  /// The drawing that runs; boards are drawn one after another.
  drawing: Option<Task<()>>,
  /// The write that waits; a later change replaces it.
  saving: Option<Task<()>>,
  /// Whether the document has a change the file does not have yet.
  unsaved: bool,
  /// The color of the selection.
  color: Entity<ColorPickerState>,
  /// What the assistant shall change about the selection.
  ask: Entity<InputState>,
  focus: FocusHandle,
  /// Whether the canvas has a window to itself.
  pub own_window: bool,
  _watch: Task<()>,
  _heard: [Subscription; 2],
}

impl EventEmitter<DesignEvent> for DesignView {}

impl Focusable for DesignView {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus.clone()
  }
}

/// The designs of a project and the time the one at `file` was last changed.
fn look(root: &Path, file: Option<&Path>) -> (Vec<PathBuf>, Option<SystemTime>) {
  let modified = file.and_then(|file| std::fs::metadata(file).ok()?.modified().ok());
  (ws_design::designs(root), modified)
}

impl DesignView {
  /// The canvas of the project at `root`, showing its first design.
  pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let color = cx.new(|cx| ColorPickerState::new(window, cx));
    let ask = cx.new(|cx| InputState::new(window, cx).placeholder(tr("designDescribeChange")));
    let picked = cx.subscribe_in(&color, window, |this, _, event: &ColorPickerEvent, window, cx| {
      let ColorPickerEvent::Change(Some(color)) = event else { return };
      this.paint(color.to_hex(), window, cx);
    });
    let asked = cx.subscribe_in(&ask, window, |this, _, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::PressEnter { .. }) {
        this.ask(window, cx);
      }
    });
    let watch = cx.spawn_in(window, async move |this, cx| loop {
      let Ok((root, file)) = this.update(cx, |this, _| (this.root.clone(), this.file.clone())) else { break };
      let (files, modified) = cx.background_executor().spawn(async move { look(&root, file.as_deref()) }).await;
      if this.update_in(cx, |this, window, cx| this.looked(files, modified, window, cx)).is_err() {
        break;
      }
      cx.background_executor().timer(WATCH).await;
    });
    // A canvas that is closed writes what it still holds.
    cx.on_release(|this, _| {
      if let (Some(document), Some(file)) = (&this.document, &this.file) {
        if this.unsaved {
          let _ = document.save(file);
        }
        // The task that keeps versions ends with the canvas, so the last state is kept here; one already kept adds nothing.
        if let Err(error) = files::keep(&this.history, file, document, this.change) {
          ws_activity::error("design", || format!("a version was not kept: {error}"));
        }
      }
    })
    .detach();
    Self {
      root,
      files: Vec::new(),
      file: None,
      document: None,
      error: None,
      modified: None,
      page: String::new(),
      camera: Camera { x: 0., y: 0., zoom: 0.1 },
      area: Rc::default(),
      fitted: false,
      tool: Tool::Select,
      selection: None,
      marked: BTreeSet::new(),
      drag: None,
      writing: None,
      undo: Vec::new(),
      redo: Vec::new(),
      renderer: None,
      history: DesignHistory::new(&ws_storage::data_dir()),
      recording: None,
      history_error: None,
      change: DesignChange::Hand,
      pictures: HashMap::new(),
      drawing: None,
      saving: None,
      unsaved: false,
      color,
      ask,
      focus: cx.focus_handle(),
      own_window: false,
      _watch: watch,
      _heard: [picked, asked],
    }
  }

  /// The project shown.
  pub fn root(&self) -> &Path {
    &self.root
  }

  /// The design on screen.
  pub fn file(&self) -> Option<&Path> {
    self.file.as_deref()
  }

  /// Takes in what a look at the folder found: a first design, or a change made by someone else.
  fn looked(&mut self, files: Vec<PathBuf>, modified: Option<SystemTime>, window: &mut Window, cx: &mut Context<Self>) {
    if files != self.files {
      self.files = files;
      cx.notify();
    }
    // A branch that was merged or removed elsewhere gives way to its main version.
    let main = self.file.as_deref().map(branches::main_of);
    let gone = self.file.as_ref().zip(main.as_ref()).is_some_and(|(file, main)| !self.files.contains(main) || (file != main && !file.exists()));
    if self.file.is_none() || gone {
      if let Some(first) = main.filter(|main| self.files.contains(main)).or_else(|| self.files.first().cloned()) {
        self.open(first, window, cx);
      }
    } else if modified != self.modified && !self.unsaved && self.drag.is_none() {
      self.reload(window, cx);
    }
  }

  /// Puts another design on screen.
  pub fn open(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.flush(cx);
    self.file = Some(file);
    self.history_error = None;
    self.page = String::new();
    self.fitted = false;
    // Nothing of the design before belongs to this one.
    self.document = None;
    self.selection = None;
    self.marked.clear();
    self.undo.clear();
    self.redo.clear();
    self.renderer = None;
    self.drawing = None;
    for (_, drawn) in self.pictures.drain() {
      let _ = window.drop_image(drawn.image);
    }
    self.reload(window, cx);
  }

  /// Reads the file again, keeping the page and, where it still stands, the selection.
  fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(file) = self.file.clone() else { return };
    self.modified = std::fs::metadata(&file).ok().and_then(|data| data.modified().ok());
    let loaded = Document::load(&file).and_then(|mut document| {
      // Pictures named as files are taken into the design, and assets a rewrite dropped are put back.
      let mut write = document.embed(&file);
      if let Some(old) = &self.document {
        write |= document.keep_assets(&old.assets);
      }
      if write {
        document.save(&file)?;
        self.modified = std::fs::metadata(&file).ok().and_then(|data| data.modified().ok());
      }
      Ok(document)
    });
    match loaded {
      // Our own write, seen late: nothing is different, and a text being written stays open.
      Ok(document) if self.document.as_ref() == Some(&document) => return,
      Ok(document) => {
        // A change from outside can be taken back like one made here.
        if let Some(old) = self.document.take() {
          self.remember_value(old.value);
        }
        let pages = document.pages();
        if !pages.iter().any(|(id, _)| *id == self.page) {
          self.page = pages.first().map(|(id, _)| id.clone()).unwrap_or_default();
          self.fitted = false;
        }
        self.selection = self.selection.take().filter(|target| document.get(target).is_some());
        self.document = Some(document);
        self.unmark_gone();
        self.error = None;
        self.record(DesignChange::File, cx);
      }
      Err(error) => {
        self.error = Some(error.into());
        self.document = None;
        self.selection = None;
      }
    }
    self.writing = None;
    self.fit_once();
    self.redraw(window, cx);
    cx.notify();
  }

  /// Makes a new design in the project and shows it.
  fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    match ws_design::create(&self.root) {
      Ok(file) => {
        self.files = ws_design::designs(&self.root);
        self.open(file, window, cx);
      }
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }

  /// Keeps a state of the document to go back to.
  fn remember_value(&mut self, value: Value) {
    self.undo.push(value);
    if self.undo.len() > HISTORY {
      self.undo.remove(0);
    }
    self.redo.clear();
  }

  /// Keeps the document as it is now, before it is changed.
  fn remember(&mut self) {
    if let Some(document) = &self.document {
      self.remember_value(document.value.clone());
    }
  }

  /// Drops the marks of boards that are not there any more, so that the count of marked boards stays true.
  fn unmark_gone(&mut self) {
    let Some(document) = &self.document else { return };
    self.marked.retain(|id| document.board(id).is_some());
  }

  /// After a change: writes it soon and draws what is different.
  fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.unsaved = true;
    self.unmark_gone();
    self.saving = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SAVE_AFTER).await;
      let _ = this.update(cx, |this, cx| {
        this.flush(cx);
        cx.notify();
      });
    }));
    self.redraw(window, cx);
    cx.notify();
  }

  /// Writes the change that waits, if one does.
  fn flush(&mut self, cx: &mut Context<Self>) {
    if !std::mem::take(&mut self.unsaved) {
      return;
    }
    let (Some(document), Some(file)) = (&self.document, &self.file) else { return };
    // Even with its pictures a design is written in a few milliseconds, and the order of the writes stays right.
    match document.save(file) {
      Ok(()) => {
        self.modified = std::fs::metadata(file).ok().and_then(|data| data.modified().ok());
        let change = std::mem::replace(&mut self.change, DesignChange::Hand);
        self.record(change, cx);
      }
      Err(error) => self.error = Some(error.into()),
    }
  }

  /// Makes one change to the document as one step of the history.
  fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Document, Option<Target>) -> Option<Target>) {
    self.remember();
    let selection = self.selection.clone();
    let Some(document) = &mut self.document else { return };
    self.selection = change(document, selection);
    self.changed(window, cx);
  }

  /// Takes one step of the history back or forward.
  fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(document) = &mut self.document else { return };
    let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
    let Some(value) = from.pop() else { return };
    to.push(std::mem::replace(&mut document.value, value));
    self.writing = None;
    self.selection = self.selection.take().filter(|target| document.get(target).is_some());
    self.changed(window, cx);
  }

  /// Removes the selection.
  fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.selection.is_none() {
      return;
    }
    self.writing = None;
    self.edit(window, cx, |document, selection| {
      if let Some(target) = selection {
        document.remove(&target);
      }
      None
    });
  }

  /// Copies the selection and selects the copy.
  fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.selection.is_some() {
      self.edit(window, cx, |document, selection| document.duplicate(&selection?));
    }
  }

  /// Sets one field of the selection.
  fn set(&mut self, key: &'static str, value: Value, window: &mut Window, cx: &mut Context<Self>) {
    if self.selection.is_some() {
      self.edit(window, cx, |document, selection| {
        let target = selection?;
        document.set(&target, key, value);
        Some(target)
      });
    }
  }

  /// Gives the selection the color picked: its words for a text, its line for a drawing, else its ground.
  fn paint(&mut self, hex: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(node) = self.selected() else { return };
    if node["type"] == "path" && !node["stroke"].is_null() {
      let width = node["stroke"]["width"].clone();
      self.set("stroke", json!({ "color": hex, "width": width }), window, cx);
    } else {
      self.set("fill", json!(hex), window, cx);
    }
  }

  /// The node or board selected.
  fn selected(&self) -> Option<&Value> {
    self.document.as_ref()?.get(self.selection.as_ref()?)
  }

  /// Selects a target, and shows its color in the picker.
  fn select(&mut self, target: Option<Target>, window: &mut Window, cx: &mut Context<Self>) {
    if self.writing.as_ref().is_some_and(|writing| Some(&writing.target) != target.as_ref()) {
      self.writing = None;
      self.focus.focus(window, cx);
    }
    self.selection = target;
    let fill = self.selected().and_then(|node| node["fill"].as_str()).map(ws_design::svg::color);
    if let Some(color) = fill.and_then(|(hex, _)| Hsla::parse_hex(&hex).ok()) {
      self.color.update(cx, |picker, cx| picker.set_value(color, window, cx));
    }
    cx.notify();
  }

  /// Opens the field for the words of a text node.
  fn write(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
    let Some(text) = self.document.as_ref().and_then(|document| document.get(&target)?["text"].as_str()) else { return };
    let text = text.to_string();
    let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6));
    input.update(cx, |input, cx| input.set_value(text, window, cx));
    let changes = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::Change) {
        let words = input.read(cx).value().to_string();
        this.wrote(words, window, cx);
      }
    });
    input.read(cx).focus_handle(cx).focus(window, cx);
    self.writing = Some(Writing { target, input, remembered: false, _changes: changes });
    cx.notify();
  }

  /// Puts the words of the field into the text node; one writing is one step of the history.
  fn wrote(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(writing) = &self.writing else { return };
    let (target, remembered) = (writing.target.clone(), writing.remembered);
    if self.document.as_ref().and_then(|document| document.get(&target)?["text"].as_str()) == Some(words.as_str()) {
      return;
    }
    if !remembered {
      self.remember();
    }
    if let Some(writing) = &mut self.writing {
      writing.remembered = true;
    }
    let Some(document) = &mut self.document else { return };
    if let Some(node) = document.get(&target) {
      // The box grows with its lines, so that it stays around what is in it.
      let size = node["size"].as_f64().unwrap_or(16.);
      let line = node["lineHeight"].as_f64().unwrap_or(size * 1.2);
      let height = frame(node).h.max(line * words.lines().count() as f64);
      document.set(&target, "h", json!(height.round()));
    }
    document.set(&target, "text", json!(words));
    self.changed(window, cx);
  }

  /// Leaves the field, then the selection or the marks, then the tool.
  fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.writing.take().is_some() {
      self.focus.focus(window, cx);
    } else if self.selection.is_some() {
      self.select(None, window, cx);
    } else if !self.marked.is_empty() {
      self.marked.clear();
    } else {
      self.tool = Tool::Select;
    }
    cx.notify();
  }

  /// Sends what is to change, with the place it is about, to the message for an assistant.
  fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let words = self.ask.read(cx).value().trim().to_string();
    let (Some(file), Some(target), Some(node)) = (&self.file, &self.selection, self.selected()) else { return };
    if words.is_empty() {
      return;
    }
    let shown = file.strip_prefix(&self.root).unwrap_or(file).display().to_string();
    let mut place = format!("board \"{}\"", target.board);
    for (depth, at) in target.path.iter().enumerate() {
      place.push_str(&format!("{}{}[{at}]", if depth == 0 { ", " } else { "." }, if depth == 0 { "nodes" } else { "children" }));
    }
    // The place says which node it is; a short look at it lets the assistant make sure.
    let mut copy = node.clone();
    if let Some(copy) = copy.as_object_mut() {
      copy.remove("nodes");
      copy.remove("children");
      copy.remove("d");
    }
    let look: String = copy.to_string().chars().take(400).collect();
    let message = trf("designAskMessage", &[&shown, &place, &look, &words]);
    // The file the assistant reads has every change made here.
    self.flush(cx);
    cx.emit(DesignEvent::Ask(message));
    self.ask.update(cx, |ask, cx| ask.set_value("", window, cx));
  }

  /// Asks for a window of its own, which reads the file: what waits is written first.
  fn enlarge(&mut self, cx: &mut Context<Self>) {
    self.flush(cx);
    cx.emit(DesignEvent::Enlarge);
  }

  /// Saves the selected board, or the board of the selected node, as a picture where the user says.
  fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(document) = &self.document else { return };
    let chosen = self.selection.as_ref().and_then(|target| document.board(&target.board));
    let Some(board) = chosen.or_else(|| document.boards().iter().find(|board| board["page"] == self.page.as_str())).cloned() else { return };
    self.export_board(board, window, cx);
  }

  /// Saves one board as a picture where the user says.
  fn export_board(&mut self, board: Value, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(document), Some(file)) = (&self.document, &self.file) else { return };
    let (renderer, assets) = (self.renderer_for(&document.assets), document.assets.clone());
    let design = file.clone();
    let name = format!("{}-{}.png", file.file_stem().and_then(|stem| stem.to_str()).unwrap_or("design"), board["id"].as_str().unwrap_or("board"));
    let downloads = self.downloads();
    let picked = cx.prompt_for_new_path(&downloads, Some(&name));
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(to))) = picked.await else { return };
      let shown = to.display().to_string();
      let done = cx
        .background_executor()
        .spawn(async move { renderer.unwrap_or_else(|| Arc::new(Renderer::new(&design, &assets))).export(&board, &to) })
        .await;
      let _ = this.update_in(cx, |_, window, cx| match done {
        Ok(()) => window.push_notification(Notification::info(trf("designSavedPicture", &[&shown])), cx),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// The renderer at hand, if it was made from these assets.
  fn renderer_for(&self, assets: &Arc<Assets>) -> Option<Arc<Renderer>> {
    self.renderer.as_ref().filter(|(made, _)| Arc::ptr_eq(made, assets)).map(|(_, renderer)| renderer.clone())
  }

  /// The boards of the page on screen.
  fn boards(&self) -> impl Iterator<Item = &Value> {
    let page = self.page.clone();
    self.document.iter().flat_map(|document| document.boards()).filter(move |board| board["page"] == page.as_str())
  }

  /// Where a rectangle of the canvas is, from the corner of the area.
  fn on_screen(&self, place: Frame) -> Bounds<Pixels> {
    let Camera { x, y, zoom } = self.camera;
    Bounds::new(
      point(px(((place.x - x) * zoom) as f32), px(((place.y - y) * zoom) as f32)),
      size(px((place.w * zoom) as f32), px((place.h * zoom) as f32)),
    )
  }

  /// The canvas rectangle of a target.
  fn place_of(&self, target: &Target) -> Option<Frame> {
    let document = self.document.as_ref()?;
    let board = frame(document.board(&target.board)?);
    if target.path.is_empty() {
      return Some(board);
    }
    let inside = document.outline(target)?;
    Some(Frame { x: board.x + inside.x, y: board.y + inside.y, ..inside })
  }

  /// Fits a rectangle of the canvas into the area: all of it, or so that it fills the area.
  fn show(&mut self, place: Frame, fill: bool) {
    let area = self.area.get().size;
    let (width, height) = (f64::from(f32::from(area.width)), f64::from(f32::from(area.height)));
    if width <= 0. || height <= 0. || place.w <= 0. || place.h <= 0. {
      return;
    }
    let (across, down) = ((width - 48.) / place.w, (height - 96.) / place.h);
    let zoom = if fill { across.max(down) } else { across.min(down) }.clamp(0.01, 8.);
    self.camera = Camera { x: place.x - (width / zoom - place.w) / 2., y: place.y - (height / zoom - place.h) / 2., zoom };
  }

  /// The rectangle around every board of the page.
  fn page_place(&self) -> Option<Frame> {
    self.boards().map(frame).reduce(|all, next| {
      let (x, y) = (all.x.min(next.x), all.y.min(next.y));
      Frame { x, y, w: (all.x + all.w).max(next.x + next.w) - x, h: (all.y + all.h).max(next.y + next.h) - y }
    })
  }

  /// Shows the whole page the first time the area and the page are both there.
  fn fit_once(&mut self) {
    if !self.fitted && self.area.get().size.width > px(0.) {
      if let Some(place) = self.page_place() {
        self.show(place, false);
        self.fitted = true;
      }
    }
  }

  /// Fits the page into the area, or lets the selected or first board fill it.
  fn zoom_to_page(&mut self, fill: bool, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = self.selection.as_ref().and_then(|target| self.place_of(&Target { board: target.board.clone(), path: Vec::new() }));
    let place = if fill { chosen.or_else(|| self.boards().next().map(frame)) } else { self.page_place() };
    if let Some(place) = place {
      self.show(place, fill);
      self.redraw(window, cx);
      cx.notify();
    }
  }

  /// Zooms by a factor, keeping the canvas point under a place of the area where it is.
  fn zoom(&mut self, factor: f64, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
    let area = self.area.get();
    let at = at.map(|at| at - area.origin).unwrap_or_else(|| point(area.size.width / 2., area.size.height / 2.));
    let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
    let camera = self.camera;
    let zoom = (camera.zoom * factor).clamp(0.01, 8.);
    self.camera = Camera { x: camera.x + x / camera.zoom - x / zoom, y: camera.y + y / camera.zoom - y / zoom, zoom };
    self.redraw(window, cx);
    cx.notify();
  }

  /// Draws the next board in view whose picture is missing or out of date, off the interface thread.
  fn redraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.drawing.is_some() {
      return;
    }
    let area = self.area.get().size;
    let sharpness = f64::from(window.scale_factor()) * self.camera.zoom;
    let Some(assets) = self.document.as_ref().map(|document| document.assets.clone()) else { return };
    let next = self.boards().find_map(|board| {
      let own = frame(board);
      let seen = self.on_screen(own);
      let inside = seen.origin.x < area.width && seen.origin.y < area.height && seen.bottom_right().x > px(0.) && seen.bottom_right().y > px(0.);
      if !inside {
        return None;
      }
      // Steps of a quarter, so that a small zoom does not draw everything again.
      let scale = (sharpness * 4.).ceil() / 4.;
      let scale = scale.clamp(0.25, (LARGEST_DRAWING / own.w.max(own.h).max(1.)).max(0.25));
      let mut hasher = DefaultHasher::new();
      // Other assets may draw the same board differently.
      Arc::as_ptr(&assets).hash(&mut hasher);
      // Where the board lies on the canvas does not change its picture.
      for (key, value) in board.as_object().into_iter().flatten() {
        if !matches!(key.as_str(), "x" | "y" | "title") {
          (key, value.to_string()).hash(&mut hasher);
        }
      }
      let key = (hasher.finish(), (scale * 1000.) as u32);
      let id = board["id"].as_str()?;
      (self.pictures.get(id).map(|drawn| drawn.key) != Some(key)).then(|| (id.to_string(), board.clone(), scale, key))
    });
    let Some((id, board, scale, key)) = next else { return };
    let Some(file) = self.file.clone() else { return };
    let renderer = self.renderer_for(&assets);
    self.drawing = Some(cx.spawn_in(window, async move |this, cx| {
      let (renderer, picture) = cx
        .background_executor()
        .spawn(async move {
          // Reading the fonts takes a moment, so it is done here, once for a design.
          let renderer = renderer.unwrap_or_else(|| Arc::new(Renderer::new(&file, &assets)));
          let picture = renderer.draw(&board, scale).and_then(|mut picture| {
            // The interface wants blue first.
            for pixel in picture.rgba.as_chunks_mut::<4>().0 {
              pixel.swap(0, 2);
            }
            let buffer = image::RgbaImage::from_raw(picture.width, picture.height, picture.rgba).ok_or("No picture.")?;
            Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
          });
          ((assets, renderer), picture)
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.drawing = None;
        this.renderer = Some(renderer);
        match picture {
          Ok(image) => {
            if let Some(old) = this.pictures.insert(id, Drawn { key, image }) {
              let _ = window.drop_image(old.image);
            }
            this.redraw(window, cx);
          }
          Err(error) => this.error = Some(error.into()),
        }
        cx.notify();
      });
    }));
  }
}

impl Render for DesignView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme();
    let (background, ground) = (theme.background, theme.muted);
    let content = match (&self.document, &self.error) {
      (Some(_), _) => self.canvas(window, cx),
      (None, Some(error)) => self.empty(error.clone(), cx),
      (None, None) => self.empty(tr("designEmpty").into(), cx),
    };
    v_flex()
      .id("design")
      .size_full()
      .bg(background)
      .key_context("DesignCanvas")
      .track_focus(&self.focus)
      .on_action(cx.listener(|this, _: &DesignUndo, window, cx| this.step(true, window, cx)))
      .on_action(cx.listener(|this, _: &DesignRedo, window, cx| this.step(false, window, cx)))
      .on_action(cx.listener(|this, _: &DesignDelete, window, cx| this.delete(window, cx)))
      .on_action(cx.listener(|this, _: &DesignDuplicate, window, cx| this.duplicate(window, cx)))
      .on_action(cx.listener(|this, _: &DesignEscape, window, cx| this.escape(window, cx)))
      .when(self.own_window, |view| view.child(gpui_kit::component::TitleBar::new().child(tr("commonDesign"))))
      .child(self.header(cx))
      .child(div().flex_1().min_h_0().w_full().bg(ground).child(content))
  }
}
