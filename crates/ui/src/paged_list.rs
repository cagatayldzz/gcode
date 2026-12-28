//! A scrolling list in a dialog that is read a page at a time, with a button for the next page.

use crate::components::load_more_button;
use crate::strings::tr;
use gpui_kit::{
  component::{label::Label, v_flex, ActiveTheme as _, WindowExt as _},
  prelude::FluentBuilder as _,
  *,
};
use std::{rc::Rc, sync::Arc};

/// How many entries a page holds.
pub(crate) const PAGE: usize = 50;

/// Reads the newest entries, at most as many as asked for. It runs off the interface thread.
type Read<T> = Arc<dyn Fn(usize) -> Result<Vec<T>, String> + Send + Sync>;

/// Draws one entry from its position in the list.
type Row<T> = Rc<dyn Fn(usize, &T, &mut App) -> AnyElement>;

/// The list and what is needed to read more of it.
pub(crate) struct PagedList<T> {
  id: &'static str,
  items: Vec<T>,
  /// How many entries were asked for so far.
  limit: usize,
  /// What is said when there is nothing to list.
  empty: SharedString,
  read: Read<T>,
  row: Row<T>,
  /// The next page while it is being read, owned here so that closing the dialog drops it.
  task: Option<Task<()>>,
}

impl<T: Send + 'static> PagedList<T> {
  /// Wraps the first page, which the caller read with a limit of [`PAGE`] before opening its dialog.
  pub(crate) fn new(
    id: &'static str,
    first: Vec<T>,
    empty: impl Into<SharedString>,
    read: impl Fn(usize) -> Result<Vec<T>, String> + Send + Sync + 'static,
    row: impl Fn(usize, &T, &mut App) -> AnyElement + 'static,
  ) -> Self {
    Self { id, items: first, limit: PAGE, empty: empty.into(), read: Arc::new(read), row: Rc::new(row), task: None }
  }

  /// Reads one page further. The entries already listed stay, also when the read fails.
  fn load_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.task.is_some() {
      return;
    }
    let (read, limit) = (self.read.clone(), self.limit + PAGE);
    let work = cx.background_executor().spawn(async move { read(limit) });
    self.task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.task = None;
        match result {
          Ok(items) => {
            this.items = items;
            this.limit = limit;
          }
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }
}

impl<T: Send + 'static> Render for PagedList<T> {
  /// The entries and, while the last read filled its limit, the button that reads further.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let row = self.row.clone();
    let rows: Vec<AnyElement> = self.items.iter().enumerate().map(|(position, item)| row(position, item, cx)).collect();
    // A full page means there may be more; a shorter one is the end.
    let more = self.items.len() >= self.limit;
    v_flex()
      .id(self.id)
      .max_h_96()
      .overflow_y_scroll()
      .gap_2()
      .when(self.items.is_empty(), |list| list.child(Label::new(self.empty.clone()).text_color(muted)))
      .children(rows)
      .when(more, |list| {
        list.child(
          div().flex_none().child(
            load_more_button("paged-more", tr("commonLoadMore"), self.task.is_some())
              .on_click(cx.listener(|this, _, window, cx| this.load_more(window, cx))),
          ),
        )
      })
  }
}
