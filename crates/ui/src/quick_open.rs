//! Quick Open (⌘P): type a few letters of a file name or path and open the best match.

use crate::strings::tr;
use crate::theme::FONT_SIZE_SM;
use gpui_kit::{
  component::{
    command::{Command, CommandItem, CommandState},
    h_flex,
    label::Label,
    v_flex, ActiveTheme as _,
  },
  *,
};
use std::{path::PathBuf, sync::Arc};

/// How many matches the list shows.
const RESULT_LIMIT: usize = 50;

/// Sent with the full path of the file the user chose.
pub(crate) struct FileChosen(pub PathBuf);

impl EventEmitter<FileChosen> for QuickOpen {}

/// Owns the file query, fuzzy results, and active row for Go to File.
pub(crate) struct QuickOpen {
  /// The project's folder, then the folders added to its window.
  roots: Vec<PathBuf>,
  /// Every file of those folders; empty until their indexes have been read.
  files: Arc<Vec<Entry>>,
  results: Vec<Entry>,
  query: SharedString,
  state: Entity<CommandState>,
  /// Numbers the searches, so a slow one never replaces the answer to a newer query.
  epoch: usize,
  _load: Task<()>,
  search: Option<Task<()>>,
}

/// One file of the list.
#[derive(Clone)]
struct Entry {
  /// Which folder the file is in, by its place in `QuickOpen::roots`.
  root: usize,
  /// The path below that folder.
  relative: SharedString,
  /// What is shown and ranked: the relative path, under the folder's name when the window has several.
  shown: SharedString,
}

impl QuickOpen {
  /// Prepare the file picker and its query input for the captured project root and the folders added beside it.
  pub fn new(root: PathBuf, folders: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let state = cx.new(|cx| CommandState::new(window, cx));
    let roots: Vec<PathBuf> = std::iter::once(root).chain(folders).collect();
    let index_roots = roots.clone();
    let load = cx.spawn(async move |this, cx| {
      let work = cx.background_executor().spawn(async move {
        let labels = if index_roots.len() > 1 {
          crate::explorer::root_labels(&index_roots.iter().map(PathBuf::as_path).collect::<Vec<_>>())
        } else {
          Vec::new()
        };
        let mut files = Vec::new();
        for (root, path) in index_roots.iter().enumerate() {
          let index = ws_index::ProjectIndex::open(&ws_storage::index_dir(), path).index;
          files.extend(index.files().iter().map(|file| {
            let relative = SharedString::from(file.path.to_string_lossy().into_owned());
            let shown = labels.get(root).map_or_else(|| relative.clone(), |label| format!("{label}/{relative}").into());
            Entry { root, relative, shown }
          }));
        }
        files
      });
      let files = work.await;
      let _ = this.update(cx, |this, cx| {
        this.files = Arc::new(files);
        this.run_search(cx);
      });
    });
    Self { roots, files: Arc::new(Vec::new()), results: Vec::new(), query: SharedString::default(), state, epoch: 0, _load: load, search: None }
  }

  /// Give keyboard input to the file query.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.state.update(cx, |state, cx| state.focus(window, cx));
  }

  /// Update the file filter and selection for the edited query.
  fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
    self.query = query.to_owned().into();
    self.run_search(cx);
  }

  /// Ranks the files for the current query without blocking the interface.
  fn run_search(&mut self, cx: &mut Context<Self>) {
    self.epoch += 1;
    let epoch = self.epoch;
    let files = self.files.clone();
    let query = self.query.clone();
    self.search = Some(cx.spawn(async move |this, cx| {
      let work = cx.background_executor().spawn(async move {
        let found = ws_index::fuzzy::rank(&query, files.iter().map(|file| file.shown.as_ref()), RESULT_LIMIT);
        found.into_iter().map(|index| files[index].clone()).collect::<Vec<_>>()
      });
      let results = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.epoch == epoch {
          this.results = results;
          cx.notify();
        }
      });
    }));
  }

  /// Send the chosen file back to the workspace.
  fn confirm(&mut self, row: usize, cx: &mut Context<Self>) {
    if let Some(file) = self.results.get(row) {
      cx.emit(FileChosen(self.roots[file.root].join(file.relative.as_ref() as &str)));
    }
  }
}

impl Render for QuickOpen {
  /// Display ranked matching paths beneath the file query.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let this = cx.entity().downgrade();
    let confirming = this.clone();
    let items = self.results.iter().map(|file| {
      let path = &file.shown;
      let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (SharedString::from(folder.to_owned()), SharedString::from(name.to_owned())),
        None => (SharedString::default(), path.clone()),
      };
      CommandItem::new().label(path.clone()).child(move |_, _| {
        h_flex()
          .gap_2()
          .items_baseline()
          .min_w_0()
          .child(Label::new(name.clone()).whitespace_nowrap())
          .child(Label::new(folder.clone()).text_size(FONT_SIZE_SM).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis())
      })
    });
    v_flex().child(
      Command::new(&self.state)
        .filterable(false)
        .bordered(false)
        .placeholder(tr("commonGoToFile"))
        .items(items)
        .empty(move |_, _, _| Label::new(tr("quickOpenNoFileMatches")).text_color(muted).p_2())
        .on_query(move |query, _, cx| {
          let _ = this.update(cx, |this, cx| this.set_query(query, cx));
        })
        .on_confirm(move |index, _, cx| {
          let _ = confirming.update(cx, |this, cx| this.confirm(index.row, cx));
        }),
    )
  }
}
