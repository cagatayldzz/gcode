//! The diff of the panel at the right, made for its narrow column: the staged and unstaged files above, and below them the diff of
//! the file chosen among them, if any. Beside a conversation only that conversation's own files are listed, and once its work left
//! the folder those its branch changes. It is apart from the diffs of the main area, so choosing a file here moves nothing there.

use crate::strings::tr;
use crate::{
  change_view::StageRequest,
  commit_view::Load,
  diff_table::{prepare, DiffTable},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{
  collections::{HashMap, HashSet},
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
};
use ws_git::{Change, ChangeKind, StageSide};

/// How tall one row of the file list is, in `rem`, so that the list can be as tall as its rows before it starts to scroll.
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

/// One row of the file list.
#[derive(Clone)]
enum ListRow {
  /// The heading of the staged or of the unstaged files.
  Heading(StageSide),
  /// Said in place of the files of a side that has none.
  Nothing(StageSide),
  /// A file under the heading of a side.
  File(StageSide, Change),
}

/// What one read of the repository found.
struct Listing {
  changes: Vec<Change>,
  counts: HashMap<PathBuf, (usize, usize)>,
  /// The changed file that was asked for, by its path in the repository.
  found: Option<PathBuf>,
}

/// The files that changed in one project and the diff of the one chosen among them.
pub(crate) struct SideDiff {
  settings: Entity<SettingsModel>,
  root: PathBuf,
  open: OpenFile,
  listing: Load<Listing>,
  /// The file whose diff is shown, and the side of the list it was chosen on.
  chosen: Option<(StageSide, PathBuf)>,
  diff: Load<Entity<DiffTable>>,
  /// The patch the shown diff was made from, so that an unchanged file keeps its scroll position and unfolded lines.
  patch: String,
  list_task: Option<Task<()>>,
  diff_task: Option<Task<()>>,
  /// Set when a read is asked for while one runs, which may have looked before the change.
  stale: bool,
  /// A file (absolute) asked to be shown, until a read of the changes found it or did not.
  wanted: Option<PathBuf>,
  /// The files (absolute) the list is limited to, those of the conversation beside it; `None` lists every change.
  own: Option<Vec<PathBuf>>,
  /// The branch and its base to list instead of the folder's changes, for work that was taken out of the folder.
  branch: Option<(String, String)>,
  scroll: UniformListScrollHandle,
}

/// A file asked to be shown has no changes in this project.
pub(crate) struct NotChanged(pub PathBuf);

impl EventEmitter<NotChanged> for SideDiff {}

/// The stage and unstage buttons ask the workspace, which owns the index.
impl EventEmitter<StageRequest> for SideDiff {}

impl SideDiff {
  /// The view of the changes of the project at `root`, which opens a file with `open`.
  pub fn new(settings: Entity<SettingsModel>, root: PathBuf, open: OpenFile) -> Self {
    Self {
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
      wanted: None,
      own: None,
      branch: None,
      scroll: UniformListScrollHandle::new(),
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
    let (root, wanted) = (self.root.clone(), self.wanted.clone());
    let (asked, own, branch) = (wanted.clone(), self.own.clone(), self.branch.clone());
    let work = cx.background_executor().spawn(async move {
      if let Some((branch, base)) = branch {
        let files = ws_git::branch_changes(&root, &branch, &base)?;
        let counts = files.iter().map(|file| (file.change.path.clone(), (file.added, file.removed))).collect();
        let changes: Vec<Change> = files.into_iter().map(|file| file.change).collect();
        let found = asked.and_then(|file| Self::find(&root, &file, &changes));
        return Ok(Listing { counts, changes, found });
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
      let found = asked.and_then(|file| Self::find(&root, &file, &changes));
      Ok(Listing { counts: ws_git::line_counts(&root), changes, found })
    });
    self.list_task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.list_task = None;
        match result {
          Ok(listing) => {
            this.keep_chosen(&listing.changes);
            let found = listing.found.clone();
            this.listing = Load::Ready(listing);
            // A file asked for during this read waits for the next one.
            if wanted.is_some() && this.wanted == wanted {
              match found {
                Some(path) => this.select(path),
                // A read that began before the change may have missed the file; the next one decides.
                None if this.stale => {}
                None => this.wanted.take().into_iter().for_each(|file| cx.emit(NotChanged(file))),
              }
            }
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

  /// Shows the diff of `file` (absolute) once the changes are read.
  pub fn show(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    self.wanted = Some(file);
    self.reload(cx);
  }

  /// The path in the repository of the change that is `file`, for a project at `root`. Both may be named through links.
  fn find(root: &Path, file: &Path, changes: &[Change]) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    // The file itself may be gone, so only its folder is resolved.
    let file = file.parent().and_then(|parent| Some(parent.canonicalize().ok()?.join(file.file_name()?))).unwrap_or_else(|| file.to_owned());
    let found = changes.iter().find(|change| {
      let top = file.ancestors().nth(change.path.components().count());
      file.ends_with(&change.path) && top.is_some_and(|top| root.starts_with(top))
    });
    found.map(|change| change.path.clone())
  }

  /// Chooses the row of a changed file and brings it into view.
  fn select(&mut self, path: PathBuf) {
    self.wanted = None;
    let Load::Ready(listing) = &self.listing else { return };
    let rows = self.rows(&listing.changes);
    // A partly staged file has two rows; the unstaged one holds what is newest.
    let row = rows.iter().enumerate().rev().find_map(|(index, row)| match row {
      ListRow::File(side, change) if change.path == path => Some((index, *side)),
      _ => None,
    });
    let Some((index, side)) = row else { return };
    if self.chosen.as_ref().is_none_or(|(_, chosen)| *chosen != path) {
      self.forget_diff();
    }
    self.chosen = Some((side, path));
    self.scroll.scroll_to_item(index, ScrollStrategy::Center);
  }

  /// Keeps the chosen file while it still has changes, following it to the other side when it was staged or unstaged. Nothing is
  /// chosen in its place when it has none left: a diff is shown only for a file the user picked.
  fn keep_chosen(&mut self, changes: &[Change]) {
    let on = |side, change: &Change| if side == StageSide::Staged { change.staged } else { change.unstaged };
    self.chosen = self.chosen.take().and_then(|(side, path)| {
      let change = changes.iter().find(|change| change.path == path)?;
      let other = if side == StageSide::Staged { StageSide::Unstaged } else { StageSide::Staged };
      Some((if on(side, change) { side } else { other }, path))
    });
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
  fn choose(&mut self, side: StageSide, path: PathBuf, cx: &mut Context<Self>) {
    if self.chosen.as_ref().is_some_and(|(at, chosen)| *at == side && *chosen == path) {
      self.chosen = None;
      self.forget_diff();
    } else {
      // A partly staged file has a row on both sides with one diff, so moving between them keeps what is shown.
      let same = self.chosen.as_ref().is_some_and(|(_, chosen)| *chosen == path);
      self.chosen = Some((side, path));
      if !same {
        self.forget_diff();
        self.read_diff(cx);
      }
    }
    cx.notify();
  }

  /// Reads the diff of the chosen file off the interface thread; a later read replaces this one.
  fn read_diff(&mut self, cx: &mut Context<Self>) {
    let Some((_, file)) = self.chosen.clone() else { return };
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
      crate::diff_view::warm(&theme, &patch);
      let prepared = prepare(&theme, &patch, &file)?;
      Ok::<_, String>(Some((patch, prepared)))
    });
    self.diff_task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.diff_task = None;
        match result {
          Ok(None) => return,
          Ok(Some((patch, prepared))) => {
            let settings = this.settings.clone();
            this.diff = Load::Ready(cx.new(|cx| DiffTable::compact(prepared, settings, cx)));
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

  /// Asks to stage the given files, or to unstage them when they are on the staged side. A renamed file takes its old path along.
  fn stage<'a>(&self, side: StageSide, changes: impl Iterator<Item = &'a Change>, cx: &mut Context<Self>) {
    let files: Vec<PathBuf> = changes.flat_map(|change| std::iter::once(change.path.clone()).chain(change.from.clone())).collect();
    if !files.is_empty() {
      cx.emit(StageRequest { root: self.root.clone(), files, side, hunk: None });
    }
  }

  /// The rows of the list: the staged files under their heading, then the unstaged ones. A branch has nothing staged, so its files
  /// stand under one heading.
  fn rows(&self, changes: &[Change]) -> Vec<ListRow> {
    let mut rows = Vec::new();
    let sides: &[StageSide] = if self.branch.is_some() { &[StageSide::Unstaged] } else { &[StageSide::Staged, StageSide::Unstaged] };
    for &side in sides {
      rows.push(ListRow::Heading(side));
      let before = rows.len();
      rows.extend(Self::on_side(changes, side).map(|change| ListRow::File(side, change.clone())));
      if rows.len() == before {
        rows.push(ListRow::Nothing(side));
      }
    }
    rows
  }

  /// The files that have changes on a side.
  fn on_side(changes: &[Change], side: StageSide) -> impl Iterator<Item = &Change> {
    changes.iter().filter(move |change| if side == StageSide::Staged { change.staged } else { change.unstaged })
  }

  /// The added and removed lines of one file or of a whole side.
  fn counts(added: usize, removed: usize, cx: &App) -> Div {
    let palette = colors(cx);
    h_flex()
      .flex_none()
      .gap_1()
      .text_size(FONT_SIZE_SM)
      .child(div().text_color(palette.new).child(format!("+{added}")))
      .child(div().text_color(palette.deleted).child(format!("-{removed}")))
  }

  /// The heading of a side: its name, how many files and lines it holds, and the button that moves all of them.
  fn heading(&self, side: StageSide, listing: &Listing, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let staged = side == StageSide::Staged;
    let files = Self::on_side(&listing.changes, side).count();
    let (added, removed) = Self::on_side(&listing.changes, side)
      .filter_map(|change| listing.counts.get(&change.path))
      .fold((0, 0), |(added, removed), (a, r)| (added + a, removed + r));
    let all = Button::new(if staged { "side-diff-unstage-all" } else { "side-diff-stage-all" })
      .ghost()
      .xsmall()
      .label(if staged { tr("sideDiffUnstageAll") } else { tr("sideDiffStageAll") })
      .on_click(cx.listener(move |this, _, _, cx| {
        if let Load::Ready(listing) = &this.listing {
          // A conflicted file is only staged by hand, one at a time, since staging it says the conflict is settled.
          this.stage(side, Self::on_side(&listing.changes, side).filter(|change| change.kind != ChangeKind::Conflicted), cx);
        }
      }));
    h_flex()
      .w_full()
      .h(rems(ROW_HEIGHT))
      .px_3()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .child(div().font_weight(FontWeight::SEMIBOLD).child(match &self.branch {
        Some((branch, _)) => SharedString::from(branch.clone()),
        None if staged => tr("gitChangesStaged").into(),
        None => tr("commonChanges").into(),
      }))
      .child(div().text_color(muted).child(files.to_string()))
      .when(added + removed > 0, |row| row.child(Self::counts(added, removed, cx)))
      .child(div().flex_1())
      .when(files > 0 && self.branch.is_none(), |row| row.child(all))
      .into_any_element()
  }

  /// One file: its icon, the folder in a soft color before the name, the size of the change and the button that moves it.
  fn file_row(&self, side: StageSide, change: &Change, listing: &Listing, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let staged = side == StageSide::Staged;
    let selected = self.chosen.as_ref().is_some_and(|(at, path)| *at == side && *path == change.path);
    let id = format!("{}-{}", if staged { "staged" } else { "unstaged" }, change.path.display());
    let counts = listing.counts.get(&change.path).copied();
    let (path, moved) = (change.path.clone(), change.clone());
    let button = Button::new(SharedString::from(format!("side-diff-move-{id}")))
      .ghost()
      .xsmall()
      .icon(if staged { IconName::Minus } else { IconName::Plus })
      .tooltip(if staged { tr("sideDiffUnstage") } else { tr("sideDiffStage") })
      .accessibility_label(if staged { tr("sideDiffUnstage") } else { tr("sideDiffStage") })
      .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.stage(side, std::iter::once(&moved), cx);
      }));
    h_flex()
      .id(SharedString::from(format!("side-diff-{id}")))
      .w_full()
      .h(rems(ROW_HEIGHT))
      .px_3()
      .gap_2()
      .items_center()
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(crate::file_icons::render(&change.path, cx))
      .child(Self::path_label(&change.path, cx).flex_1())
      .when_some(counts, |row, (added, removed)| row.child(Self::counts(added, removed, cx)))
      .when(self.branch.is_none(), |row| row.child(button))
      .on_click(cx.listener(move |this, _, _, cx| this.choose(side, path.clone(), cx)))
      // The row says which files are listed, also where it has no button.
      .test_support()
      .into_any_element()
  }

  /// A path on one line: the folder gives way first, so the name stays readable in a narrow panel.
  fn path_label(path: &Path, cx: &App) -> Div {
    let palette = colors(cx);
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().filter(|parent| !parent.as_os_str().is_empty()).map(|parent| format!("{}/", parent.display()));
    h_flex()
      .min_w_0()
      .overflow_hidden()
      .whitespace_nowrap()
      .text_size(FONT_SIZE_SM)
      .children(folder.map(|folder| div().min_w_0().truncate().text_color(palette.text_secondary).child(folder)))
      .child(div().flex_none().child(name))
  }

  /// The list of files, as tall as its rows up to a share of the panel, or up to all of it while no diff is shown below.
  fn list(&self, listing: &Listing, cx: &mut Context<Self>) -> impl IntoElement {
    let rows = self.rows(&listing.changes);
    let height = rems(rows.len() as f32 * ROW_HEIGHT);
    let list = uniform_list(
      "side-diff-files",
      rows.len(),
      cx.processor(move |this, range: Range<usize>, _, cx| {
        let Load::Ready(listing) = &this.listing else { return Vec::new() };
        rows
          .get(range)
          .unwrap_or_default()
          .iter()
          .map(|row| match row {
            ListRow::Heading(side) => this.heading(*side, listing, cx),
            ListRow::Nothing(side) => div()
              .h(rems(ROW_HEIGHT))
              .px_3()
              .text_size(FONT_SIZE_SM)
              .text_color(cx.theme().muted_foreground)
              .child(if *side == StageSide::Staged { tr("sideDiffNoStaged") } else { tr("sideDiffNoUnstaged") })
              .into_any_element(),
            ListRow::File(side, change) => this.file_row(*side, change, listing, cx),
          })
          .collect()
      }),
    )
    .track_scroll(&self.scroll)
    .size_full();
    let share = if self.chosen.is_some() { 0.45 } else { 1. };
    div().flex_none().w_full().h(height).max_h(relative(share)).border_b_1().border_color(colors(cx).border).child(list)
  }

  /// The diff of the chosen file in a card headed by its path.
  fn card(&self, file: &Path, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = file.parent().filter(|parent| !parent.as_os_str().is_empty()).map(|parent| format!("{}/", parent.display()));
    let totals = match &self.diff {
      Load::Ready(table) => Some(table.read(cx).line_totals()),
      _ => None,
    };
    let (open, relative_path) = (self.open.clone(), SharedString::from(file.to_string_lossy().into_owned()));
    let header = h_flex()
      .flex_none()
      .px_3()
      .py_1p5()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .child(crate::file_icons::render(file, cx))
      .child(div().flex_none().text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).child(name))
      .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(muted).children(folder))
      .children(totals.map(|(added, removed)| Self::counts(added, removed, cx)))
      .child(
        Button::new("side-diff-open")
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/code-xml.svg"))
          .tooltip(tr("allChangesOpenExplorer"))
          .accessibility_label(tr("allChangesOpenExplorer"))
          .on_click(move |_, window, cx| open(relative_path.clone(), window, cx)),
      );
    let body = match &self.diff {
      Load::Loading => {
        h_flex().gap_2().p_3().child(Spinner::new().small()).child(Label::new(tr("commonLoading")).text_color(muted)).into_any_element()
      }
      Load::Failed(message) => Label::new(message.clone()).p_3().text_color(muted).into_any_element(),
      Load::Ready(table) => div().size_full().child(table.clone()).into_any_element(),
    };
    v_flex()
      .size_full()
      .overflow_hidden()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(header)
      .child(div().flex_1().min_h_0().child(body))
  }
}

impl Render for SideDiff {
  /// The files and the diff of the chosen one, or the state of the first read.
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
    let list = self.list(listing, cx);
    let card = self.chosen.as_ref().map(|(_, file)| file.clone()).map(|file| self.card(&file, cx));
    v_flex().size_full().min_h_0().child(list).child(div().flex_1().min_h_0().p_2().children(card)).into_any_element()
  }
}
