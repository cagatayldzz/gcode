//! The modal behind the eye of a Storage row: the files and folders that take the space of one part, largest first.

use super::storage::size_of;
use crate::attachment_view::{display_name, Preview};
use crate::components::{size_label, time_ago, CenteredModal as _, MODAL_WIDE};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    spinner::Spinner,
    v_flex, Icon, Sizable as _, WindowExt as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::{
  ops::Range,
  path::{Path, PathBuf},
  time::SystemTime,
};

/// The height of one row of the list in rems, which `h_12` draws.
const ROW_REMS: f32 = 3.;

/// The most rows the list shows before it scrolls.
const SHOWN_ROWS: usize = 9;

/// One file or folder of the shown folder.
struct Entry {
  /// The name as it is read, without the time in front of a kept attachment.
  name: SharedString,
  path: PathBuf,
  /// The bytes of the file or of everything in the folder.
  bytes: u64,
  folder: bool,
  modified: Option<SystemTime>,
}

/// Lists what `folder` holds, largest first, leaving out the names in `skip`. Walks every subfolder, so it is slow.
fn read(folder: &Path, skip: &[&str]) -> std::io::Result<Vec<Entry>> {
  let listing = match std::fs::read_dir(folder) {
    Ok(listing) => listing,
    // A part that was never written has no folder yet, which is the same as an empty one.
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(error) => return Err(error),
  };
  let mut entries: Vec<Entry> = listing
    .flatten()
    .filter(|entry| !skip.iter().any(|name| entry.file_name() == *name))
    .map(|entry| {
      let path = entry.path();
      // The metadata of the entry itself: a link is listed as the link, never as what it points at.
      let metadata = entry.metadata().ok();
      Entry {
        name: display_name(&path).into(),
        bytes: size_of(&path),
        folder: metadata.as_ref().is_some_and(std::fs::Metadata::is_dir),
        modified: metadata.and_then(|metadata| metadata.modified().ok()),
        path,
      }
    })
    .collect();
  entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
  Ok(entries)
}

/// The content of the modal: one folder at a time, with the way back to where it started.
struct Contents {
  /// The folder the modal was opened on; the way back ends here.
  root: PathBuf,
  /// Names left out of `root`, which have rows of their own on the page.
  skip: Vec<&'static str>,
  /// The folder that is shown.
  folder: PathBuf,
  /// `None` while the folder is read.
  entries: Option<Vec<Entry>>,
  /// Why the folder could not be read.
  failure: Option<SharedString>,
  /// The running read; replaced, and so cancelled, when another folder is opened.
  job: Option<Task<()>>,
  scroll: UniformListScrollHandle,
}

impl Contents {
  /// Starts reading `root`.
  fn new(root: PathBuf, skip: Vec<&'static str>, cx: &mut Context<Self>) -> Self {
    let folder = root.clone();
    let mut contents = Self { root, skip, folder: folder.clone(), entries: None, failure: None, job: None, scroll: UniformListScrollHandle::new() };
    contents.open(folder, cx);
    contents
  }

  /// Shows `folder`, reading it off the interface thread.
  fn open(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
    // Only the folder the modal was opened on leaves names out.
    let skip = if folder == self.root { self.skip.clone() } else { Vec::new() };
    self.folder = folder.clone();
    self.entries = None;
    self.failure = None;
    self.scroll = UniformListScrollHandle::new();
    let work = cx.background_spawn(async move { read(&folder, &skip) });
    self.job = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        match result {
          Ok(entries) => this.entries = Some(entries),
          Err(error) => this.failure = Some(trf("storageContentsFailed", &[&error.to_string()]).into()),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// One row: what it is, its name and age, its size. A press enters a folder or opens a file with the system.
  fn row(&self, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let (path, folder) = (entry.path.clone(), entry.folder);
    let reveal = entry.path.clone();
    let id: SharedString = entry.path.to_string_lossy().into_owned().into();
    let age = entry.modified.map(time_ago);
    h_flex()
      .id(id.clone())
      .h_12()
      .w_full()
      .px_3()
      .gap_3()
      .items_center()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      // Pictures and videos show themselves; everything else gets the icon of its kind.
      .child(div().flex_none().size_8().rounded_md().overflow_hidden().bg(palette.surface_alt).child(Preview::new(entry.path.clone())))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(div().truncate().child(entry.name.clone()))
          .children(age.map(|age| div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(age))),
      )
      .child(div().flex_none().text_color(palette.text_secondary).child(size_label(entry.bytes)))
      .child(
        Button::new(SharedString::from(format!("storage-reveal-{id}")))
          .xsmall()
          .ghost()
          .icon(Icon::empty().path("icons/folder-open.svg"))
          .tooltip(tr("commonRevealInFinder"))
          .on_click(move |_, _, cx| {
            // The press is for this button alone, not for the row under it.
            cx.stop_propagation();
            cx.reveal_path(&reveal);
          }),
      )
      // The chevron tells a folder that can be entered from a file.
      .child(
        div()
          .flex_none()
          .size_4()
          .when(folder, |slot| slot.child(Icon::empty().path("icons/chevron-right.svg").size_4().text_color(palette.text_secondary))),
      )
      .on_click(cx.listener(move |this, _, _, cx| {
        if folder {
          this.open(path.clone(), cx);
        } else {
          cx.open_with_system(&path);
        }
      }))
      .into_any_element()
  }

  /// The rows in sight.
  fn rows(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let entries = self.entries.as_deref().unwrap_or_default();
    entries.get(range).unwrap_or_default().iter().map(|entry| self.row(entry, cx)).collect()
  }

  /// The way back, where the list is and what it adds up to.
  fn heading(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let inside = self.folder != self.root;
    let place = self.folder.strip_prefix(&self.root).ok().filter(|_| inside).map(|path| path.display().to_string());
    let summary = self.entries.as_ref().map(|entries| {
      let bytes: u64 = entries.iter().map(|entry| entry.bytes).sum();
      trf("storageContentsSummary", &[&entries.len(), &size_label(bytes)])
    });
    let reveal = self.folder.clone();
    h_flex()
      .gap_2()
      .items_center()
      .when(inside, |heading| {
        heading.child(
          Button::new("storage-contents-back").small().ghost().icon(Icon::empty().path("icons/arrow-left.svg")).tooltip(tr("commonBack")).on_click(
            cx.listener(|this, _, _, cx| {
              if let Some(parent) = this.folder.parent().map(Path::to_path_buf) {
                this.open(parent, cx);
              }
            }),
          ),
        )
      })
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .children(place.map(|place| div().truncate().child(place)))
          .children(summary.map(|summary| div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(summary))),
      )
      .child(
        Button::new("storage-contents-reveal").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&reveal)),
      )
  }
}

impl Render for Contents {
  /// The heading over the list, or over what stands for it while there is nothing to list.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let heading = self.heading(cx);
    let middle = || h_flex().h_24().w_full().justify_center().items_center().text_color(palette.text_secondary);
    let body = match (&self.failure, self.entries.as_ref().map(Vec::len)) {
      (Some(failure), _) => middle().child(failure.clone()),
      (None, None) => middle().child(Spinner::new()),
      (None, Some(0)) => middle().child(tr("storageContentsEmpty")),
      (None, Some(count)) => {
        // Only the rows in sight are built, since a part can hold thousands of files.
        let list = uniform_list("storage-contents", count, cx.processor(Self::rows)).track_scroll(&self.scroll).size_full();
        let scrollbar = Scrollbar::new(&self.scroll)
          .id("storage-contents-scrollbar")
          .axis(ScrollbarAxis::Vertical)
          .mode(ScrollbarMode::Scrolling)
          .viewport_from_layout();
        div().relative().w_full().h(rems(ROW_REMS * count.min(SHOWN_ROWS) as f32)).child(list).child(div().absolute().inset_0().child(scrollbar))
      }
    };
    v_flex().w_full().gap_3().child(heading).child(body.border_1().border_color(palette.border).rounded_md().overflow_hidden())
  }
}

/// Opens the modal that lists `folder` under `title`, leaving out the names in `skip`.
pub(super) fn show(title: &'static str, folder: PathBuf, skip: Vec<&'static str>, window: &mut Window, cx: &mut App) {
  let contents = cx.new(|cx| Contents::new(folder, skip, cx));
  window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).width(MODAL_WIDE).p_5().child(contents.clone()));
}
