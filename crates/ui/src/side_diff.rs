//! The changes of the panel at the right: the branch, a box to commit and push, and the changed files under their filter, each
//! ticked while the commit takes it. The diff of the file chosen among them opens in a column of its own at the right of the list. Beside a conversation only that conversation's own files are
//! listed, and once its work left the folder those its branch changes. The files of a turn under review stay listed after
//! they are committed, though no commit takes them again. It is apart from the diffs of the main area, so choosing a
//! file here moves nothing there.

use crate::strings::{tr, trn};
use crate::{
  attachment_marks::Kind,
  attachment_view::Preview,
  commit_view::Load,
  diff_table::{prepare, DiffTable},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use crate::{
  components::{kind_color, path_bar},
  diff_view::{set_wraps, wraps},
  menu::MenuButton as _,
  SelectNextRow, SelectPreviousRow,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{
  collections::{HashMap, HashSet},
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
};
use ws_git::{Change, ChangeKind};

/// How tall one row of the file list is, in `rem`.
const ROW_HEIGHT: f32 = 1.75;

/// Opens a changed file, named by its path in the repository.
pub(crate) type OpenFile = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// A file's path without links in its folder, so that the same file named two ways compares equal. The folder alone is resolved,
/// since the file itself may have been deleted.
pub(crate) fn resolved(file: &Path) -> PathBuf {
  match (file.parent().and_then(|parent| parent.canonicalize().ok()), file.file_name()) {
    (Some(parent), Some(name)) => parent.join(name),
    _ => file.to_owned(),
  }
}

/// What one read of the repository found.
struct Listing {
  changes: Vec<Change>,
  /// The lines added and removed in each file, by its path in the repository.
  counts: HashMap<PathBuf, (usize, usize)>,
  /// The branch checked out, shown over the list.
  head: SharedString,
}

/// What the column of the chosen file shows of it.
enum FileView {
  /// The changed lines of a text file.
  Lines(Entity<DiffTable>),
  /// A picture, which has no lines: the file on disk, shown small.
  Picture(PathBuf),
}

/// The files that changed in one project and the diff of the one chosen among them.
pub(crate) struct SideDiff {
  settings: Entity<SettingsModel>,
  root: PathBuf,
  open: OpenFile,
  listing: Load<Listing>,
  /// The file whose diff is shown.
  chosen: Option<PathBuf>,
  diff: Load<FileView>,
  /// The patch the shown diff was made from, so that an unchanged file keeps its scroll position and unfolded lines.
  patch: String,
  list_task: Option<Task<()>>,
  diff_task: Option<Task<()>>,
  /// Set when a read is asked for while one runs, which may have looked before the change.
  stale: bool,
  /// The files (absolute) the list is limited to, those of the conversation beside it; `None` lists every change.
  own: Option<Vec<PathBuf>>,
  /// The branch and its base to list instead of the folder's changes, for work that was taken out of the folder.
  branch: Option<(String, String)>,
  scroll: UniformListScrollHandle,
  /// Held by the file list, so that ↑ and ↓ move through the files while it has the keyboard.
  focus: FocusHandle,
  /// The message of the next commit; empty leaves it to the generator.
  message: Entity<InputState>,
  /// A commit or the writing of its message runs.
  busy: bool,
  /// The files the user unticked, which the next commit leaves out. Kept by path, so that a new read does not tick them again.
  excluded: HashSet<PathBuf>,
  /// The words the list is narrowed to.
  filter: Entity<InputState>,
  _typed: [Subscription; 2],
}

/// What the commit box asks the workspace to do, which owns the settings and the accounts.
#[derive(Clone)]
pub(crate) enum CommitAsk {
  /// Write a message for these files into the box.
  Generate { root: PathBuf, files: Vec<PathBuf> },
  /// Commit these files, and push the branch when asked to.
  Commit { root: PathBuf, files: Vec<PathBuf>, message: String, push: bool },
}

impl EventEmitter<CommitAsk> for SideDiff {}

/// The small picture of a changed file was clicked, which the window shows large.
pub(crate) struct ShowPicture(pub PathBuf);

// Let the window open the picture, as it does those of a conversation.
impl EventEmitter<ShowPicture> for SideDiff {}

impl SideDiff {
  /// The view of the changes of the project at `root`, which opens a file with `open`.
  pub fn new(settings: Entity<SettingsModel>, root: PathBuf, open: OpenFile, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let message = cx.new(|cx| InputState::new(window, cx).placeholder(tr("workspaceMessageCommit")));
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonFilter")));
    let filtered = cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    });
    // ⌘↩ commits from the box, as the hint in it says.
    let typed = cx.subscribe(&message, |this: &mut Self, _, event: &InputEvent, cx| match event {
      InputEvent::PressEnter { secondary: true, .. } => this.ask_commit(false, cx),
      InputEvent::Change => cx.notify(),
      _ => {}
    });
    Self {
      message,
      busy: false,
      excluded: HashSet::new(),
      filter,
      _typed: [typed, filtered],
      settings,
      root,
      open,
      listing: Load::Loading,
      chosen: None,
      diff: Load::Loading,
      patch: String::new(),
      list_task: None,
      diff_task: None,
      stale: false,
      own: None,
      branch: None,
      scroll: UniformListScrollHandle::new(),
      focus: cx.focus_handle(),
    }
  }

  /// Limits the list to `own` files (absolute), or lifts the limit with `None`. With a `branch` and its base the files that branch
  /// changes are listed instead. It applies from the next read.
  pub fn limit(&mut self, own: Option<Vec<PathBuf>>, branch: Option<(String, String)>) {
    self.own = own;
    // The diff of the folder and that of the branch differ, so a shown one is not kept across.
    if self.branch != branch {
      self.branch = branch;
      self.chosen = None;
      self.forget_diff();
    }
  }

  /// The changes among the `own` files. Changes are named from the top of the repository, which a project may be a folder of.
  fn owned(root: &Path, own: &[PathBuf], changes: Vec<Change>) -> Result<Vec<Change>, String> {
    let top = ws_git::repository_root(root)?;
    let own: HashSet<PathBuf> = own.iter().map(|file| resolved(file)).collect();
    // A rename is the conversation's when either of its names is.
    let is_own = |path: &PathBuf| own.contains(&resolved(&top.join(path)));
    Ok(changes.into_iter().filter(|change| is_own(&change.path) || change.from.as_ref().is_some_and(is_own)).collect())
  }

  /// Reads the changed files again, then the diff of the chosen one.
  pub fn reload(&mut self, cx: &mut Context<Self>) {
    if self.list_task.is_some() {
      self.stale = true;
      return;
    }
    let (root, own, branch) = (self.root.clone(), self.own.clone(), self.branch.clone());
    let work = cx.background_executor().spawn(async move {
      if let Some((branch, base)) = branch {
        let files = ws_git::branch_changes(&root, &branch, &base)?;
        let counts = files.iter().map(|file| (file.change.path.clone(), (file.added, file.removed))).collect();
        let changes: Vec<Change> = files.into_iter().map(|file| file.change).collect();
        return Ok(Listing { changes, counts, head: branch.into() });
      }
      let summary = ws_git::summary(&root).ok_or_else(|| tr("sideDiffNotGit").to_string())?;
      if let Some(error) = summary.status_error {
        return Err(error);
      }
      // What others changed in the folder is left out before anything is looked up, counted or staged from the list.
      let changes = match &own {
        Some(own) => Self::owned(&root, own, summary.changes)?,
        None => summary.changes,
      };
      let counts = ws_git::line_counts(&root);
      Ok(Listing { changes, counts, head: summary.branch.clone().into() })
    });
    self.list_task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.list_task = None;
        match result {
          Ok(listing) => {
            this.keep_chosen(&listing.changes);
            this.listing = Load::Ready(listing);
            this.read_diff(cx);
          }
          Err(error) => this.listing = Load::Failed(error.into()),
        }
        if std::mem::take(&mut this.stale) {
          this.reload(cx);
        }
        cx.notify();
      });
    }));
  }

  /// Keeps the chosen file while it still has changes. Nothing is chosen in its place when it has none left: a diff is shown only
  /// for a file the user picked.
  fn keep_chosen(&mut self, changes: &[Change]) {
    self.chosen = self.chosen.take().filter(|path| changes.iter().any(|change| change.path == *path));
    // The diff of a file that left the list must not stay behind for the next one that is chosen.
    if self.chosen.is_none() {
      self.forget_diff();
    }
  }

  /// Drops the shown diff and the read of it.
  fn forget_diff(&mut self) {
    (self.diff, self.diff_task) = (Load::Loading, None);
    self.patch.clear();
  }

  /// Shows the diff of a file of the list, or closes it when the row that is already chosen is clicked again.
  fn choose(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let same = self.chosen.as_ref() == Some(&path);
    self.chosen = (!same).then_some(path);
    self.forget_diff();
    self.read_diff(cx);
    cx.notify();
  }

  /// Shows the diff of the file `step` rows from the chosen one and brings its row into view. With none chosen, ↓ takes the first
  /// file and ↑ the last. Stops at the ends.
  fn choose_adjacent(&mut self, step: isize, cx: &mut Context<Self>) {
    let Load::Ready(listing) = &self.listing else { return };
    // Only the rows the filter leaves on screen are walked.
    let shown = self.listed(&listing.changes, cx);
    let Some(last) = shown.len().checked_sub(1) else { return };
    let current = self.chosen.as_ref().and_then(|chosen| shown.iter().position(|change| change.path == *chosen));
    let row = match current {
      Some(row) => row.saturating_add_signed(step).min(last),
      None if step > 0 => 0,
      None => last,
    };
    let path = shown[row].path.clone();
    // Nearest leaves the list still while the row is already in view.
    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    // Choosing the chosen file again closes its diff, which a key held at either end must not do.
    if self.chosen.as_ref() != Some(&path) {
      self.choose(path, cx);
    }
  }

  /// Reads the diff of the chosen file off the interface thread; a later read replaces this one.
  fn read_diff(&mut self, cx: &mut Context<Self>) {
    let Some(file) = self.chosen.clone() else { return };
    let from = match &self.listing {
      Load::Ready(listing) => listing.changes.iter().find(|change| change.path == file).and_then(|change| change.from.clone()),
      _ => None,
    };
    let previous = matches!(self.diff, Load::Ready(_)).then(|| self.patch.clone());
    let (root, theme) = (self.root.clone(), crate::diff_view::highlight_theme(cx));
    let branch = self.branch.clone();
    let work = cx.background_executor().spawn(async move {
      let patch = match (&branch, &from) {
        (Some((branch, base)), _) => ws_git::branch_file_diff(&root, branch, base, &file)?,
        (None, Some(from)) => ws_git::renamed_file_diff(&root, &file, from)?,
        (None, None) => ws_git::file_diff(&root, &file)?,
      };
      if previous.as_deref() == Some(patch.as_str()) {
        return Ok(None);
      }
      // A picture has no lines to compare, so the file itself is shown. Not one that was deleted, and not for a branch, whose
      // version is not the one on disk.
      let picture = (branch.is_none() && Kind::drawn(&file) == Kind::Image && patch.lines().any(|line| line.starts_with("Binary files ")))
        .then(|| ws_git::workdir_file(&root, &file))
        .flatten()
        .filter(|path| path.is_file());
      let prepared = match picture {
        Some(path) => Err(path),
        None => {
          crate::diff_view::warm(&theme, &patch);
          Ok(prepare(&theme, &patch, &file)?)
        }
      };
      Ok::<_, String>(Some((patch, prepared)))
    });
    self.diff_task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.diff_task = None;
        match result {
          Ok(None) => return,
          Ok(Some((patch, prepared))) => {
            this.diff = Load::Ready(match prepared {
              Ok(prepared) => {
                let settings = this.settings.clone();
                FileView::Lines(cx.new(|cx| DiffTable::compact(prepared, settings, cx)))
              }
              Err(path) => {
                // Pictures are kept by path, so one written anew would still show as it was.
                ImageSource::from(path.clone()).remove_asset(cx);
                FileView::Picture(path)
              }
            });
            this.patch = patch;
          }
          Err(error) => {
            this.diff = Load::Failed(error.into());
            this.patch.clear();
          }
        }
        cx.notify();
      });
    }));
  }

  /// Whether a commit can take this file: a conflicted one is resolved first.
  fn committable(&self, change: &Change) -> bool {
    change.kind != ChangeKind::Conflicted
  }

  /// Whether a commit takes this file: every one it can that the user did not untick.
  fn included(&self, change: &Change) -> bool {
    self.committable(change) && !self.excluded.contains(&change.path)
  }

  /// How many files a commit from the box takes.
  fn included_count(&self) -> usize {
    let Load::Ready(listing) = &self.listing else { return 0 };
    listing.changes.iter().filter(|change| self.included(change)).count()
  }

  /// The paths a commit from the box takes. The filter only narrows what is seen, so it takes no file out of the commit.
  fn committed_files(&self) -> Vec<PathBuf> {
    let Load::Ready(listing) = &self.listing else { return Vec::new() };
    listing
      .changes
      .iter()
      .filter(|change| self.included(change))
      // A renamed file takes its old path along.
      .flat_map(|change| std::iter::once(change.path.clone()).chain(change.from.clone()))
      .collect()
  }

  /// Asks the workspace to commit what the box would take.
  fn ask_commit(&mut self, push: bool, cx: &mut Context<Self>) {
    let files = self.committed_files();
    if self.busy || self.branch.is_some() || files.is_empty() {
      return;
    }
    let message = self.message.read(cx).value().trim().to_string();
    cx.emit(CommitAsk::Commit { root: self.root.clone(), files, message, push });
  }

  /// Marks a commit, or the writing of its message, as running or done.
  pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
    self.busy = busy;
    cx.notify();
  }

  /// Writes `text` into the message box; an empty one after a commit.
  pub fn set_message(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
    self.message.update(cx, |input, cx| input.set_value(text, window, cx));
  }

  /// The files the list shows: those whose path holds the words of the filter.
  fn listed<'a>(&self, changes: &'a [Change], cx: &App) -> Vec<&'a Change> {
    let words = self.filter.read(cx).value().trim().to_lowercase();
    changes.iter().filter(|change| words.is_empty() || change.path.to_string_lossy().to_lowercase().contains(&words)).collect()
  }

  /// The added and removed lines of a file.
  fn counts(added: usize, removed: usize, cx: &App) -> Div {
    let palette = colors(cx);
    h_flex()
      .flex_none()
      .gap_1()
      .text_size(FONT_SIZE_SM)
      .child(div().text_color(palette.new).child(format!("+{added}")))
      .child(div().text_color(palette.deleted).child(format!("-{removed}")))
  }

  /// The line over the list: the box that ticks every file or none, how many files changed, and the button that reads them again.
  fn heading(&self, listing: &Listing, cx: &mut Context<Self>) -> Stateful<Div> {
    let count = listing.changes.len();
    let ticked = count > 0
      && listing.changes.iter().all(|change| !self.committable(change) || self.included(change))
      && listing.changes.iter().any(|change| self.committable(change));
    let every = self.branch.is_none().then(|| {
      Checkbox::new("side-diff-include-all").checked(ticked).accessibility_label(tr("sideDiffIncludeAll")).on_click(cx.listener(
        |this, ticked: &bool, _, cx| {
          this.excluded.clear();
          if let (false, Load::Ready(listing)) = (*ticked, &this.listing) {
            this.excluded.extend(listing.changes.iter().map(|change| change.path.clone()));
          }
          cx.notify();
        },
      ))
    });
    h_flex()
      .id("side-diff-changes")
      .flex_none()
      .w_full()
      .h(rems(ROW_HEIGHT))
      .px_3()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .children(every)
      .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(trn(count, "sideDiffChangedFile", "gitPanelCountChangedFiles")))
      .child(
        Button::new("side-diff-refresh")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path(crate::components::REFRESH_ICON))
          .tooltip(tr("commonRefresh"))
          .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
      )
  }

  /// One file: the box that puts it in the commit, its icon and name, where it was renamed from, its lines and the letter of the
  /// change.
  fn file_row(&self, change: &Change, counted: Option<(usize, usize)>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let selected = self.chosen.as_ref() == Some(&change.path);
    let id = change.path.display().to_string();
    let path = change.path.clone();
    let include = self.branch.is_none().then(|| {
      let path = change.path.clone();
      Checkbox::new(SharedString::from(format!("side-diff-include-{id}")))
        .checked(self.included(change))
        .disabled(!self.committable(change))
        .accessibility_label(tr("sideDiffInclude"))
        .on_click(cx.listener(move |this, ticked: &bool, _, cx| {
          // The row under the box opens the diff, which ticking must not do.
          cx.stop_propagation();
          if *ticked {
            this.excluded.remove(&path);
          } else {
            this.excluded.insert(path.clone());
          }
          cx.notify();
        }))
    });
    // As Git tools mark them: a new file that is not staged is untracked.
    let letter = match change.kind {
      ChangeKind::New if change.staged => "A",
      ChangeKind::New => "U",
      ChangeKind::Modified => "M",
      ChangeKind::Deleted => "D",
      ChangeKind::Renamed => "R",
      ChangeKind::Conflicted => "!",
    };
    let name = change.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let from = change.from.as_ref().map(|from| SharedString::from(format!("← {}", from.display())));
    // The folder is left to the pointer, so that the names have the row.
    let whole = SharedString::from(id.clone());
    h_flex()
      .id(SharedString::from(format!("side-diff-file-{id}")))
      .w_full()
      .h(rems(ROW_HEIGHT))
      .px_3()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .children(include)
      .child(crate::file_icons::render(&change.path, cx))
      .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name))
      .child(div().flex_1().min_w_0().truncate().text_color(palette.text_secondary).children(from))
      .children(counted.map(|(added, removed)| Self::counts(added, removed, cx)))
      .child(div().flex_none().w_3().font_weight(FontWeight::SEMIBOLD).text_color(kind_color(change.kind, &palette)).child(letter))
      .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
      .on_click(cx.listener(move |this, _, _, cx| this.choose(path.clone(), cx)))
      // The row says which files are listed.
      .test_support()
      .into_any_element()
  }

  /// The list of files, which takes the room under the filter.
  fn list(&self, listing: &Listing, cx: &mut Context<Self>) -> impl IntoElement {
    let shown: Vec<Change> = self.listed(&listing.changes, cx).into_iter().cloned().collect();
    let list = uniform_list(
      "side-diff-files",
      shown.len(),
      cx.processor(move |this, range: Range<usize>, _, cx| {
        let Load::Ready(listing) = &this.listing else { return Vec::new() };
        let counted: Vec<_> = shown.get(range).unwrap_or_default().iter().map(|change| (change, listing.counts.get(&change.path).copied())).collect();
        counted.into_iter().map(|(change, counts)| this.file_row(change, counts, cx)).collect()
      }),
    )
    .track_scroll(&self.scroll)
    .size_full();
    // The Kit's scrollbar over the right edge of the rows: shown while they scroll, faded out when they rest.
    let scrollbar =
      Scrollbar::new(&self.scroll).id("side-diff-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Scrolling).viewport_from_layout();
    div()
      .relative()
      .flex_1()
      .min_h_0()
      .w_full()
      // A click on a row gives the list the keyboard, and Tab reaches it, so that the arrow keys work either way.
      .key_context("SideDiffList")
      .track_focus(&self.focus.clone().tab_index(0).tab_stop(true))
      .on_action(cx.listener(|this, _: &SelectPreviousRow, _, cx| this.choose_adjacent(-1, cx)))
      .on_action(cx.listener(|this, _: &SelectNextRow, _, cx| this.choose_adjacent(1, cx)))
      .child(list)
      .child(div().absolute().inset_0().child(scrollbar))
  }

  /// The line between the heading and the files that narrows them. It has no box of its own, so that it reads as a part of the list
  /// and not as one more field of the commit.
  fn filter_row(&self, cx: &App) -> Div {
    let search = Icon::new(IconName::Search).size_3p5().text_color(cx.theme().muted_foreground);
    div()
      .flex_none()
      .px_1()
      .pb_1()
      .border_b_1()
      .border_color(colors(cx).border)
      .child(Input::new(&self.filter).small().appearance(false).prefix(search))
  }

  /// The branch, the message of the next commit, and the button that commits and pushes with the commit alone in its menu.
  fn commit_box(&self, listing: &Listing, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let head = h_flex()
      .gap_1p5()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .child(Icon::empty().path("icons/git-branch.svg").size_3p5().text_color(muted))
      .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(listing.head.clone()));
    let top = v_flex().flex_none().gap_2().p_2().border_b_1().border_color(palette.border).child(head);
    // Work that left the folder is on its branch already, so there is nothing to commit here.
    if self.branch.is_some() {
      return top;
    }
    let count = self.included_count();
    let ready = !self.busy && count > 0;
    let generate = Button::new("side-diff-generate")
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/sparkles.svg"))
      .tooltip(tr("sideDiffGenerate"))
      .accessibility_label(tr("sideDiffGenerate"))
      .disabled(!ready)
      .on_click(cx.listener(|this, _, _, cx| {
        let files = this.committed_files();
        cx.emit(CommitAsk::Generate { root: this.root.clone(), files });
      }));
    // Filled only while it can act (or is acting), so that it stands apart from the fields around it without a washed-out fill.
    let filled = ready || self.busy;
    let commit = Button::new("side-diff-commit")
      .when(filled, |button| button.primary())
      .small()
      .flex_1()
      .icon(IconName::Check)
      .label(trn(count, "sideDiffCommitPushFile", "sideDiffCommitPushFiles"))
      .loading(self.busy)
      .disabled(!ready)
      .on_click(cx.listener(|this, _, _, cx| this.ask_commit(true, cx)));
    let view = cx.weak_entity();
    let more = Button::new("side-diff-commit-more")
      .when(filled, |button| button.primary())
      .small()
      .icon(IconName::ChevronDown)
      .accessibility_label(tr("summaryGitActions"))
      .disabled(!ready)
      .native_dropdown_menu(move |menu, _, _| {
        let view = view.clone();
        menu.item(PopupMenuItem::new(tr("summaryCommit")).icon(Icon::empty().path("icons/git-commit-horizontal.svg")).on_click(move |_, _, cx| {
          let _ = view.update(cx, |this, cx| this.ask_commit(false, cx));
        }))
      });
    top.child(Input::new(&self.message).small().suffix(generate)).child(h_flex().w_full().gap_1().child(commit).child(more))
  }

  /// The small picture of a changed file, which a click shows large.
  fn thumbnail(path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
    let shown = path.clone();
    let frame = div()
      .id("side-diff-thumbnail")
      .test_support()
      .size_48()
      .max_w_full()
      .rounded_md()
      .border_1()
      .border_color(colors(cx).border)
      .overflow_hidden()
      .cursor_pointer()
      .tooltip(|window, cx| Tooltip::new(tr("sideDiffShowPicture")).build(window, cx))
      .on_click(cx.listener(move |_, _, _, cx| cx.emit(ShowPicture(shown.clone()))))
      .child(Preview::new(path).framed());
    h_flex().w_full().p_3().justify_center().child(frame).into_any_element()
  }

  /// The column of the chosen file: its tab, the folders to it, the size of the change with the steps through it, and the diff.
  /// `None` while no file is chosen.
  pub fn render_file(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let file = self.chosen.clone()?;
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let table = match &self.diff {
      Load::Ready(FileView::Lines(table)) => Some(table.clone()),
      _ => None,
    };
    let totals = table.as_ref().map(|table| table.read(cx).line_totals());
    let (open, relative_path) = (self.open.clone(), SharedString::from(file.to_string_lossy().into_owned()));
    let tab = h_flex()
      .flex_none()
      .h_10()
      .px_2()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(crate::file_icons::render(&file, cx))
      .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).child(name))
      .child(
        Button::new("side-diff-open")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/code-xml.svg"))
          .tooltip(tr("allChangesOpenExplorer"))
          .accessibility_label(tr("allChangesOpenExplorer"))
          .on_click(move |_, window, cx| open(relative_path.clone(), window, cx)),
      )
      .child(
        Button::new("side-diff-file-close")
          .ghost()
          .xsmall()
          .icon(IconName::Close)
          .tooltip(tr("sideDiffCloseFile"))
          .accessibility_label(tr("sideDiffCloseFile"))
          .on_click(cx.listener(|this, _, _, cx| {
            this.chosen = None;
            this.forget_diff();
            cx.notify();
          })),
      );
    let parts: Vec<String> = file.iter().map(|part| part.to_string_lossy().into_owned()).collect();
    let wrap = wraps(cx);
    let path = h_flex()
      .flex_none()
      .px_3()
      .py_1()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      // The button copies the path as it is on disk, while the text parts its folders with marks for reading.
      .child(div().flex_1().min_w_0().child(path_bar("side-diff", &file.to_string_lossy(), &parts.join(" › "), muted)))
      .child(Button::new("side-diff-wrap").ghost().xsmall().label(tr("sideDiffWrap")).when(wrap, |button| button.bg(palette.selected)).on_click(
        cx.listener(move |_, _, _, cx| {
          set_wraps(!wrap, cx);
          cx.refresh_windows();
        }),
      ));
    let steps = table.clone().map(|table| {
      let step = |id: &'static str, icon: IconName, about: &'static str, forward: bool| {
        let table = table.clone();
        Button::new(id)
          .ghost()
          .xsmall()
          .icon(icon)
          .tooltip(about)
          .accessibility_label(about)
          .on_click(move |_, _, cx| table.update(cx, |table, cx| table.step(forward, cx)))
      };
      h_flex().gap_1().child(step("side-diff-previous", IconName::ChevronUp, tr("commonPreviousChange"), false)).child(step(
        "side-diff-next",
        IconName::ChevronDown,
        tr("commonNextChange"),
        true,
      ))
    });
    let bar = h_flex()
      .flex_none()
      .px_3()
      .py_1()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .children(totals.map(|(added, removed)| Self::counts(added, removed, cx)))
      .child(div().flex_1())
      .children(steps);
    let body = match &self.diff {
      Load::Loading => {
        h_flex().gap_2().p_3().child(Spinner::new().small()).child(Label::new(tr("commonLoading")).text_color(muted)).into_any_element()
      }
      Load::Failed(message) => Label::new(message.clone()).p_3().text_color(muted).into_any_element(),
      Load::Ready(FileView::Lines(table)) => div().size_full().child(table.clone()).into_any_element(),
      Load::Ready(FileView::Picture(path)) => Self::thumbnail(path.clone(), cx),
    };
    // The surrounding split draws the divider at the file column's left edge.
    Some(v_flex().size_full().overflow_hidden().child(tab).child(path).child(bar).child(div().flex_1().min_h_0().child(body)).into_any_element())
  }
}

impl Render for SideDiff {
  /// The commit box over the files, or the state of the first read.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let listing = match &self.listing {
      Load::Loading => return crate::components::skeleton_lines(16),
      Load::Failed(error) => return Label::new(error.clone()).p_4().text_color(cx.theme().danger).into_any_element(),
      Load::Ready(listing) => listing,
    };
    if listing.changes.is_empty() {
      return Label::new(tr("allChangesNoChanges")).p_4().text_color(muted).into_any_element();
    }
    let top = self.commit_box(listing, cx);
    let heading = self.heading(listing, cx);
    let filter = self.filter_row(cx);
    let list = self.list(listing, cx);
    v_flex().size_full().min_h_0().child(top).child(heading).child(filter).child(list).into_any_element()
  }
}
