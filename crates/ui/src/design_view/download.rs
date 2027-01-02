//! Choosing several boards and pictures of the design and saving them into one zip file.

use super::*;
use crate::components::CenteredModal as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::{
  button::{Button, ButtonVariants as _},
  checkbox::Checkbox,
  dialog::DialogFooter,
  label::Label,
  scroll::ScrollableElement as _,
  spinner::Spinner,
  Sizable as _, StyledExt as _,
};
use std::collections::BTreeSet;

/// Something of a design that can be saved as a file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pick {
  /// A board, by its id.
  Board(String),
  /// A picture the design carries, by its name.
  Image(String),
}

/// One line of the list: what it saves, what it is called and, for a board, how large it is.
struct Row {
  pick: Pick,
  label: SharedString,
  size: Option<SharedString>,
}

/// Tells apart the notifications about one archive, so that the outcome replaces the one that says it is being made.
struct Saving;

/// The list in the download dialog, with what is ticked in it.
struct Choices {
  /// The lines under their headings: one group for each page that has boards, and one for the pictures.
  groups: Vec<(SharedString, Vec<Row>)>,
  picked: BTreeSet<Pick>,
}

impl Choices {
  /// Ticks or unticks the given lines.
  fn pick(&mut self, picks: &[Pick], on: bool, cx: &mut Context<Self>) {
    for pick in picks {
      if on {
        self.picked.insert(pick.clone());
      } else {
        self.picked.remove(pick);
      }
    }
    cx.notify();
  }

  /// A box that ticks all of `picks` at once: ticked when all of them are, and with a dash when only some are. How many
  /// of them are ticked stands at the end of its line.
  fn all(&self, id: SharedString, label: SharedString, picks: Vec<Pick>, cx: &mut Context<Self>) -> Checkbox {
    let ticked = picks.iter().filter(|pick| self.picked.contains(pick)).count();
    let checked = ticked == picks.len();
    let count = SharedString::from(format!("{ticked}/{}", picks.len()));
    // A click on a box with a dash ticks the rest, as the box itself is not ticked.
    line(id, label, Some(count), cx)
      .checked(checked)
      .indeterminate(!checked && ticked > 0)
      .on_click(cx.listener(move |this, _, _, cx| this.pick(&picks, !checked, cx)))
  }
}

/// A box over the whole width of the list: its name, cut short where there is no room, and a quiet note at the end.
fn line(id: SharedString, label: SharedString, note: Option<SharedString>, cx: &App) -> Checkbox {
  let muted = cx.theme().muted_foreground;
  Checkbox::new(id).w_full().px_3().py_1p5().accessibility_label(label.clone()).child(
    h_flex()
      .gap_3()
      .justify_between()
      .child(div().flex_1().min_w_0().truncate().child(label))
      .children(note.map(|note| div().flex_none().text_xs().text_color(muted).child(note))),
  )
}

impl Render for Choices {
  /// The box for everything, then a framed list of each group with its own box and its lines.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let every = self.groups.iter().flat_map(|(_, rows)| rows.iter().map(|row| row.pick.clone())).collect();
    let (border, heading_fill, hover) = (cx.theme().border, cx.theme().muted, cx.theme().list_hover);
    let mut list = v_flex();
    for (number, (heading, rows)) in self.groups.iter().enumerate() {
      let picks = rows.iter().map(|row| row.pick.clone()).collect();
      // The heading is unique enough for an id only together with its place, since two pages may have one name.
      let all = self.all(format!("design-pick-group-{number}-{heading}").into(), heading.clone(), picks, cx);
      list = list.child(all.bg(heading_fill).font_semibold().when(number > 0, |all| all.border_t_1().border_color(border)));
      for row in rows {
        let (id, pick) = match &row.pick {
          Pick::Board(id) => (format!("design-pick-board-{id}"), row.pick.clone()),
          Pick::Image(name) => (format!("design-pick-image-{name}"), row.pick.clone()),
        };
        list = list.child(
          line(id.into(), row.label.clone(), row.size.clone(), cx)
            .pl_8()
            .hover(|line| line.bg(hover))
            .checked(self.picked.contains(&pick))
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.pick(std::slice::from_ref(&pick), *on, cx))),
        );
      }
    }
    v_flex().gap_2().child(self.all("design-pick-all".into(), tr("commonSelectAll").into(), every, cx)).child(
      div()
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .child(div().id("design-picks").max_h(rems(22.)).overflow_y_scrollbar().child(list)),
    )
  }
}

/// The title of a board without its own size, which the list shows beside it. Titles often spell the size out between
/// dots, as in "iPhone 1179×2556 · 1/5"; a title that is nothing but the size is kept.
fn without_size(title: &str, size: &str) -> String {
  let cut = title.replace(size, "");
  let parts: Vec<String> = cut.split('·').map(|part| part.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
  let short = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
  if short.is_empty() {
    title.to_string()
  } else {
    short
  }
}

impl DesignView {
  /// The boards marked on the canvas, or else the board of the selection.
  fn chosen_boards(&self) -> BTreeSet<String> {
    match self.marked.is_empty() {
      false => self.marked.clone(),
      true => self.selection.iter().map(|target| target.board.clone()).collect(),
    }
  }

  /// Marks a board for downloading, or takes the mark away. The board that was selected counts as the first mark.
  pub(super) fn mark(&mut self, board: String, window: &mut Window, cx: &mut Context<Self>) {
    if self.marked.is_empty() {
      self.marked = self.chosen_boards();
    }
    if !self.marked.remove(&board) {
      self.marked.insert(board);
    }
    self.select(None, window, cx);
  }

  /// Every board of the design, in the order of the file.
  pub(super) fn every_board(&self) -> Vec<Pick> {
    let boards = self.document.iter().flat_map(|document| document.boards());
    boards.filter_map(|board| Some(Pick::Board(board["id"].as_str()?.to_string()))).collect()
  }

  /// Shows what can be saved, with the marked or selected boards ticked, or else every board of the page.
  pub(super) fn choose_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(document) = &self.document else { return };
    let mut groups = Vec::new();
    for (page, name) in document.pages() {
      let rows: Vec<Row> = document
        .boards()
        .iter()
        .filter(|board| board["page"] == page.as_str())
        .filter_map(|board| {
          let id = board["id"].as_str()?;
          let own = frame(board);
          let size = format!("{}×{}", own.w, own.h);
          let label = without_size(board["title"].as_str().unwrap_or(id), &size);
          Some(Row { pick: Pick::Board(id.to_string()), label: label.into(), size: Some(size.into()) })
        })
        .collect();
      if !rows.is_empty() {
        groups.push((SharedString::from(name), rows));
      }
    }
    let images: Vec<Row> =
      document.images().into_iter().map(|name| Row { label: name.clone().into(), size: None, pick: Pick::Image(name) }).collect();
    if !images.is_empty() {
      groups.push((tr("designPictures").into(), images));
    }
    let mut chosen = self.chosen_boards();
    if chosen.is_empty() {
      chosen = self.boards().filter_map(|board| Some(board["id"].as_str()?.to_string())).collect();
    }
    let picked = chosen.into_iter().map(Pick::Board).collect();
    let choices = cx.new(|_| Choices { groups, picked });
    let view = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
      let (view, list) = (view.clone(), choices.clone());
      let count = choices.read(cx).picked.len();
      let save = Button::new("design-download-save").primary().label(trf("designDownloadPicked", &[&count])).on_click(move |_, window, cx| {
        let picks: Vec<Pick> = list.read(cx).picked.iter().cloned().collect();
        if picks.is_empty() {
          return;
        }
        window.close_dialog(cx);
        view.update(cx, |this, cx| this.save_picks(picks, window, cx));
      });
      let selected = Label::new(trf("rowsSelected", &[&count])).text_sm().text_color(cx.theme().muted_foreground);
      dialog.centered_modal().title(tr("designDownload")).p_5().child(choices.clone()).footer(
        DialogFooter::new()
          .items_center()
          // The count stands at the start of the footer and pushes the buttons to its end.
          .child(div().flex_1().child(selected))
          .child(Button::new("design-download-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(save),
      )
    });
  }

  /// Saves the picked boards and pictures where the user says: several go into one zip file, made off the interface
  /// thread while a notification says so, and a single one is saved as it is.
  pub(super) fn save_picks(&mut self, picks: Vec<Pick>, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(document), Some(file)) = (&self.document, &self.file) else { return };
    let (renderer, assets) = (self.renderer_for(&document.assets), document.assets.clone());
    let design = file.clone();
    let mut boards = Vec::new();
    let mut images = Vec::new();
    for pick in picks {
      match pick {
        Pick::Board(id) => boards.extend(document.board(&id).cloned()),
        Pick::Image(name) => images.push(name),
      }
    }
    // An archive of one file would only be something more to unpack.
    match (boards.as_slice(), images.as_slice()) {
      ([], []) => return,
      ([board], []) => {
        let board = board.clone();
        return self.export_board(board, window, cx);
      }
      ([], [name]) => return self.save_image(name.clone(), window, cx),
      _ => {}
    }
    let stem = design.file_stem().and_then(|stem| stem.to_str()).unwrap_or("design").to_string();
    let picked = cx.prompt_for_new_path(&self.downloads(), Some(&format!("{stem}.zip")));
    cx.spawn_in(window, async move |_, cx| {
      let Ok(Ok(Some(to))) = picked.await else { return };
      let shown = to.display().to_string();
      let key = SharedString::from(shown.clone());
      // It stays until the outcome takes its place, and the window can be used meanwhile.
      let told = cx.update(|window, cx| {
        let preparing = Notification::new().id1::<Saving>(key.clone()).title(tr("designDownload")).autohide(false).content(|_, _, _| {
          h_flex().gap_2().items_center().text_sm().child(Spinner::new().small()).child(Label::new(tr("processPreparing"))).into_any_element()
        });
        window.push_notification(preparing, cx);
      });
      if told.is_err() {
        return;
      }
      let done = cx
        .background_executor()
        .spawn(async move {
          let renderer = renderer.unwrap_or_else(|| Arc::new(Renderer::new(&design, &assets)));
          ws_design::export::save_zip(&renderer, &assets, &stem, &boards, &images, &to)
        })
        .await;
      // Through the window, not the view, so that the outcome is told even if the view is gone by now.
      let _ = cx.update(|window, cx| {
        let outcome = match done {
          Ok(count) => Notification::success(trf("designSavedPictures", &[&count, &shown])),
          Err(error) => crate::failure(error),
        };
        window.push_notification(outcome.id1::<Saving>(key), cx);
      });
    })
    .detach();
  }
}
