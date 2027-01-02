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
  Sizable as _,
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

/// One line of the list: what it saves and what it is called.
struct Row {
  pick: Pick,
  label: SharedString,
}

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

  /// A box that ticks all of `picks` at once, ticked when all of them are.
  fn all(&self, id: SharedString, label: SharedString, picks: Vec<Pick>, cx: &mut Context<Self>) -> Checkbox {
    let checked = picks.iter().all(|pick| self.picked.contains(pick));
    Checkbox::new(id).label(label).checked(checked).on_click(cx.listener(move |this, on: &bool, _, cx| this.pick(&picks, *on, cx)))
  }
}

impl Render for Choices {
  /// The box for everything, then each group with its own box and its lines.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let every = self.groups.iter().flat_map(|(_, rows)| rows.iter().map(|row| row.pick.clone())).collect();
    let mut list = v_flex().gap_3();
    for (number, (heading, rows)) in self.groups.iter().enumerate() {
      let picks = rows.iter().map(|row| row.pick.clone()).collect();
      // The heading is unique enough for an id only together with its place, since two pages may have one name.
      let mut group = v_flex().gap_1p5().child(self.all(format!("design-pick-group-{number}-{heading}").into(), heading.clone(), picks, cx));
      for row in rows {
        let (id, pick) = match &row.pick {
          Pick::Board(id) => (format!("design-pick-board-{id}"), row.pick.clone()),
          Pick::Image(name) => (format!("design-pick-image-{name}"), row.pick.clone()),
        };
        group = group.child(
          div().pl_6().child(
            Checkbox::new(SharedString::from(id))
              .label(row.label.clone())
              .checked(self.picked.contains(&pick))
              .on_click(cx.listener(move |this, on: &bool, _, cx| this.pick(std::slice::from_ref(&pick), *on, cx))),
          ),
        );
      }
      list = list.child(group);
    }
    v_flex()
      .gap_3()
      .child(self.all("design-pick-all".into(), tr("commonSelectAll").into(), every, cx))
      .child(div().id("design-picks").max_h(rems(22.)).overflow_y_scrollbar().child(list))
      .child(Label::new(trf("rowsSelected", &[&self.picked.len()])).text_color(cx.theme().muted_foreground))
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
          let label = format!("{} · {}×{}", board["title"].as_str().unwrap_or(id), own.w, own.h);
          Some(Row { pick: Pick::Board(id.to_string()), label: label.into() })
        })
        .collect();
      if !rows.is_empty() {
        groups.push((SharedString::from(name), rows));
      }
    }
    let images: Vec<Row> = document.images().into_iter().map(|name| Row { label: name.clone().into(), pick: Pick::Image(name) }).collect();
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
      dialog.centered_modal().title(tr("designDownload")).p_5().child(choices.clone()).footer(
        DialogFooter::new()
          .child(Button::new("design-download-cancel").outline().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(save),
      )
    });
  }

  /// Saves the picked boards and pictures where the user says: several go into one zip file, made off the interface
  /// thread behind a dialog that says so, and a single one is saved as it is.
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
      // The dialog cannot be dismissed: it is closed below, once the file is there or could not be made.
      let opened = cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
          let preparing = h_flex().gap_2().items_center().justify_center().child(Spinner::new().small()).child(Label::new(tr("processPreparing")));
          dialog.centered_modal().close_button(false).overlay_closable(false).keyboard(false).p_5().child(preparing)
        });
      });
      if opened.is_err() {
        return;
      }
      let done = cx
        .background_executor()
        .spawn(async move {
          let renderer = renderer.unwrap_or_else(|| Arc::new(Renderer::new(&design, &assets)));
          ws_design::export::save_zip(&renderer, &assets, &stem, &boards, &images, &to)
        })
        .await;
      // Through the window, not the view, so that the dialog is closed even if the view is gone by now.
      let _ = cx.update(|window, cx| {
        window.close_dialog(cx);
        match done {
          Ok(count) => window.push_notification(Notification::info(trf("designSavedPictures", &[&count, &shown])), cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    })
    .detach();
  }
}
