//! The History view of the Git tab: the branch's commits grouped by age, searchable and narrowed to those not pushed, each one
//! unfolding into the files it changed.

use super::commit_graph::ROW_HEIGHT;
use super::render_history::CommitMarks;
use super::*;
use crate::history_rows::{history_rows, HistoryRow, NOT_PUSHED};
use crate::strings::{tr, trf, trn};
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::{list, ListAlignment, ListState};

/// About the height of a commit's row of three lines: what the list assumes of a row it has not measured.
const COMMIT_ROW_HEIGHT: Pixels = px(84.);

/// How far beyond the view rows are built, so that scrolling does not show gaps.
const HISTORY_OVERDRAW: Pixels = px(200.);

/// How long the pointer rests on a commit before its card appears, so that moving across the list does not flash one per row.
const COMMIT_CARD_DELAY: Duration = Duration::from_millis(400);

/// How long the card takes to fade in once the wait is over.
const COMMIT_CARD_FADE: Duration = Duration::from_millis(150);

/// The wait of one commit's card.
struct CommitCardWait {
  ready: bool,
  _timer: Task<()>,
}

/// The card with a commit's whole message, which fades in after [`COMMIT_CARD_DELAY`].
#[derive(IntoElement)]
struct CommitCard {
  id: SharedString,
  summary: SharedString,
  detail: SharedString,
}

impl RenderOnce for CommitCard {
  /// Draws nothing until the wait is over. The wait lives as long as the card is asked for on every frame: leaving the row drops it
  /// with its timer, and the next visit waits and fades in anew.
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let key = SharedString::from(format!("commit-card-{}", self.id));
    let wait = window.use_keyed_state(key.clone(), cx, |_, cx| CommitCardWait {
      ready: false,
      _timer: cx.spawn(async move |wait, cx| {
        cx.background_executor().timer(COMMIT_CARD_DELAY).await;
        // The state is gone if the pointer left in the meantime.
        let _ = wait.update(cx, |wait: &mut CommitCardWait, cx| {
          wait.ready = true;
          cx.notify();
        });
      }),
    });
    if !wait.read(cx).ready {
      return div().into_any_element();
    }
    let muted = cx.theme().muted_foreground;
    v_flex()
      .popover_style(cx)
      .w_80()
      .ml_1()
      .p_2()
      .gap_1()
      .child(self.summary)
      .child(div().text_xs().text_color(muted).child(self.detail))
      .with_animation(key, Animation::new(COMMIT_CARD_FADE).with_easing(ease_in_out), |card, shown| card.opacity(shown))
      .into_any_element()
  }
}

/// The History list as it is drawn: computed when the history or the search changes, never while drawing.
pub(super) struct HistoryList {
  rows: Vec<HistoryRow>,
  /// A search or a filter narrows the rows.
  narrowed: bool,
  /// How many commits are not pushed.
  unpushed: usize,
  /// The newest commit the remote has.
  published: Option<usize>,
  /// Builds and measures only the rows in view.
  list: ListState,
  /// The commit under the pointer, whose card is shown beside its row.
  hovered: Option<String>,
}

impl Default for HistoryList {
  /// An empty list, filled by `rebuild_history`.
  fn default() -> Self {
    Self {
      rows: Vec::new(),
      narrowed: false,
      unpushed: 0,
      published: None,
      list: ListState::new(0, ListAlignment::Top, HISTORY_OVERDRAW).with_uniform_item_height(COMMIT_ROW_HEIGHT),
      hovered: None,
    }
  }
}

/// What is known about the files of one commit that was opened in a list.
pub(super) struct CommitFiles {
  /// The list is unfolded.
  open: bool,
  /// `None` while they are being read.
  files: Option<Rc<Vec<ws_git::Change>>>,
}

impl Workspace {
  /// Unfolds a commit into its files, or folds it again. A commit never changes, so its files are read once.
  pub(super) fn toggle_commit_files(&mut self, id: String, cx: &mut Context<Self>) {
    if let Some(entry) = self.commit_files.get_mut(&id) {
      // A second click while the files are still being read changes nothing: they unfold when they arrive.
      if entry.files.is_some() {
        entry.open = !entry.open;
        cx.notify();
      }
      return;
    }
    let Some(root) = self.projects.active.clone() else { return };
    self.commit_files.insert(id.clone(), CommitFiles { open: false, files: None });
    let commit = id.clone();
    let work = cx.background_executor().spawn(async move { ws_git::commit_detail(&root, &commit) });
    cx.spawn(async move |this, cx| {
      let found = work.await;
      let _ = this.update(cx, |this, cx| {
        match found {
          // The list unfolds only now, so that it slides open with its rows in it.
          Ok(detail) => {
            this.commit_files.insert(id, CommitFiles { open: true, files: Some(Rc::new(detail.files)) });
          }
          Err(error) => {
            this.commit_files.remove(&id);
            let failure = crate::failure(trf("graphReadCommitFailed", &[&error]));
            cx.defer(move |cx| {
              if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| window.push_notification(failure, cx));
              }
            });
          }
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Shows the change one commit made to one file in the main area.
  fn open_commit_file(&mut self, id: String, file: PathBuf, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.selected_commit = Some(id.clone());
    // The file row was clicked, so it takes the highlight from the commit row.
    self.commit_file_chosen = true;
    self.selected_change = None;
    self.all_changes_open = false;
    self.commit_view.update(cx, |view, cx| view.show_file(root, id, file, cx));
    cx.notify();
  }

  /// Whether a commit's own row is highlighted: it is the shown commit and none of its files was clicked since.
  pub(super) fn commit_row_selected(&self, id: &str) -> bool {
    !self.commit_file_chosen && self.selected_commit.as_deref() == Some(id)
  }

  /// Brings the History list up to the commits and the search: called whenever either changes.
  pub(super) fn rebuild_history(&mut self, cx: &mut Context<Self>) {
    let query = self.history_filter.read(cx).value().trim().to_lowercase();
    let unpushed = self.history.iter().filter(|commit| commit.unpushed).count();
    // Pushing the last local commit leaves nothing to narrow to, so the filter lets go by itself.
    let only_local = self.history_unpushed_only && unpushed > 0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    let rows = history_rows(&self.history, &query, only_local, now);
    let more = self.history.len() >= self.history_limit;
    let list = &mut self.history_list;
    list.narrowed = only_local || !query.is_empty();
    list.unpushed = unpushed;
    list.published = self.history.iter().position(|commit| !commit.unpushed);
    list.rows = rows;
    // The button that reads the next page is the last item. Where the list was scrolled to stays.
    let top = list.list.logical_scroll_top();
    list.list.reset(list.rows.len() + usize::from(more));
    list.list.scroll_to(top);
    cx.notify();
  }

  /// Whether the list no longer says what `history` and the page size do about a further page.
  pub(super) fn history_list_stale(&self) -> bool {
    self.history_list.list.item_count() != self.history_list.rows.len() + usize::from(self.history.len() >= self.history_limit)
  }

  /// Scrolls the History list so that the commit at `index` of the history is in view.
  pub(super) fn reveal_history_commit(&self, index: usize) {
    if let Some(row) = self.history_list.rows.iter().position(|row| row.index == index) {
      self.history_list.list.scroll_to_reveal_item(row);
    }
  }

  /// The search field and the two filters over the commits of the branch, and the commits.
  pub(super) fn graph_list(&self, cx: &mut Context<Self>) -> AnyElement {
    v_flex()
      .size_full()
      .min_w_0()
      .child(div().flex_none().px_3().pb_2().child(crate::components::filter_input(&self.history_filter, cx)))
      .children(self.history_scope(cx))
      // A column, so the list below takes the height that is left and scrolls inside it, with its scrollbar.
      .child(v_flex().flex_1().min_h_0().child(self.commit_rows(cx)))
      .into_any_element()
  }

  /// All commits, or only those the remote does not have yet; offered while there is such a commit.
  fn history_scope(&self, cx: &mut Context<Self>) -> Option<Div> {
    let unpushed = self.history.iter().filter(|commit| commit.unpushed).count();
    if unpushed == 0 {
      return None;
    }
    let choice = |id: &'static str, label: String, only: bool, cx: &mut Context<Self>| {
      let chosen = self.history_unpushed_only == only;
      let button = Button::new(id).xsmall().cursor_pointer().label(label).on_click(cx.listener(move |this, _, _, cx| {
        this.history_unpushed_only = only;
        this.rebuild_history(cx);
      }));
      if chosen {
        button.outline().selected(true)
      } else {
        button.ghost()
      }
    };
    let all = choice("history-all", tr("commonAll").into(), false, cx);
    let local = choice("history-unpushed", trf("graphNotPushedUnpushed", &[&unpushed]), true, cx);
    Some(h_flex().flex_none().px_3().pb_2().gap_1().child(all).child(local))
  }

  /// The commits of the branch, newest first. Only the rows in view are built, so scrolling costs the same however many are loaded.
  fn commit_rows(&self, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    if self.history.is_empty() {
      return Label::new(tr("graphNoCommitsYet2")).px_3().py_2().text_color(muted).into_any_element();
    }
    let history = &self.history_list;
    let rows = list(history.list.clone(), cx.processor(|this, ix: usize, _, cx| this.history_item(ix, cx))).size_full();
    // Tab reaches the list, so that the arrow keys work without a first click. The list draws no focus ring: the highlighted row
    // already shows where the arrow keys are.
    let focus = self.history_focus.clone().tab_index(0).tab_stop(true);
    let body = div().id("history-list").relative().size_full().key_context("HistoryList").track_focus(&focus).child(rows);
    // The Kit's scrollbar stays over the list's right edge, so the long history can be seen and dragged.
    let scrollbar = crate::components::ListScrollbar(history.list.clone());
    let unmatched = (history.rows.is_empty() && history.narrowed).then(|| Label::new(tr("graphNoCommitsMatch")).px_3().py_2().text_color(muted));
    v_flex()
      .flex_1()
      .min_h_0()
      .children(unmatched)
      .child(crate::components::scrolling_row_in_mode(body, &scrollbar, "history-scrollbar", ScrollbarMode::Always, cx))
      .into_any_element()
  }

  /// Takes the card of the commit under the pointer away.
  fn hide_commit_card(&mut self, cx: &mut Context<Self>) {
    // Scrolling reports many events; only the one that removes a card needs a new frame.
    if self.history_list.hovered.take().is_some() {
      cx.notify();
    }
  }

  /// One item of the History list: a commit with its heading and files or, after the last commit, the button for the next page.
  fn history_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let Some(&HistoryRow { index, heading }) = self.history_list.rows.get(ix) else {
      // A button of its own under the last commit: the next page is read only when it is pressed.
      return div()
        .w_full()
        .p_3()
        .child(
          crate::components::load_more_button("history-more", trf("graphLoadHistoryPage", &[&HISTORY_PAGE]), false)
            .on_click(cx.listener(|this, _, _, cx| this.load_more_history(cx))),
        )
        .into_any_element();
    };
    let Some(commit) = self.history.get(index) else { return div().into_any_element() };
    let unpushed = self.history_list.unpushed;
    // Where the remote's branch stands, which only a branch with an upstream has.
    let published = self.history_list.published.filter(|_| self.git.as_ref().and_then(|git| git.sync.as_ref()).is_some_and(|sync| sync.upstream));
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // What still has to be pushed comes under a heading of its own; the rest under the stretch of time it falls in.
    let heading = heading.map(|heading| {
      let (text, color) = if commit.unpushed {
        (trf("graphNotPushedUnpushed2", &[&tr(NOT_PUSHED), &unpushed]), palette.modified)
      } else {
        (heading.to_string(), muted)
      };
      div().w_full().px_3().pt_2().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(color).child(text)
    });
    let marks = CommitMarks {
      branch: self.git.as_ref().filter(|_| index == 0).map(|git| SharedString::from(git.branch.clone())),
      published: published == Some(index),
      hover: Some(self.history_list.hovered.as_deref() == Some(commit.id.as_str())),
    };
    v_flex().flex_none().w_full().min_w_0().children(heading).child(self.commit_entry(commit, "commit-fold", marks, cx)).into_any_element()
  }

  /// Gives a History row the card with its commit's whole message, shown beside the row once the pointer has rested on it.
  pub(super) fn with_commit_card(&self, row: Stateful<Div>, commit: &CommitInfo, hovered: bool, cx: &mut Context<Self>) -> Stateful<Div> {
    let summary = SharedString::from(commit.summary.clone());
    let detail = SharedString::from(format!(
      "{} · {} · {}{}",
      commit.short,
      commit.author,
      ago_long(commit.time),
      if commit.unpushed { tr("graphNotPushedYet") } else { "" }
    ));
    let hover_id = commit.id.clone();
    // The card is tied to the row rather than the pointer, so this is tracked here instead of using a tooltip.
    row
      .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
        // Entering the next row may be reported before leaving the last one, so a row only clears its own card.
        if *hovered {
          this.history_list.hovered = Some(hover_id.clone());
        } else if this.history_list.hovered.as_deref() == Some(hover_id.as_str()) {
          this.history_list.hovered = None;
        }
        cx.notify();
      }))
      // A press or a scroll ends the look at the row: the menu takes its place, or the row moves away from the pointer.
      .on_any_mouse_down(cx.listener(|this, _, _, cx| this.hide_commit_card(cx)))
      .on_scroll(cx.listener(|this, _, _, cx| this.hide_commit_card(cx)))
      .when(hovered, |row| {
        // An empty box at the top right corner of the row is where the card starts, so it opens beside the row and grows
        // downwards. It is deferred to be drawn above the other panels, and snaps into the window near its bottom edge.
        let card = CommitCard { id: commit.id.clone().into(), summary, detail };
        row.child(div().absolute().top_0().right_0().child(deferred(anchored().snap_to_window().child(card)).with_priority(1)))
      })
  }

  /// What unfolds under a commit, and whether it is open: its files on a card set in from the row, so
  /// that they read as the content of that commit and not as further commits. There is no card until the files are read.
  pub(super) fn unfolded_files(&self, id: &str, cx: &mut Context<Self>) -> (bool, Option<AnyElement>) {
    let Some(entry) = self.commit_files.get(id) else { return (false, None) };
    let (open, files) = (entry.open, entry.files.clone());
    let card = files.map(|files| {
      let palette = colors(cx);
      // The heading is tinted and ruled off, which tells the count apart from the files under it.
      let heading = div()
        .w_full()
        .px_2()
        .py_1()
        .bg(palette.hover)
        .border_b_1()
        .border_color(crate::theme::row_divider(&palette))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(trn(files.len(), "commonFile2", "commonFiles"));
      let rows = self.commit_file_rows(id, &files, cx);
      let card = v_flex().w_full().min_w_0().overflow_hidden().rounded_md().border_1().border_color(palette.border);
      div().w_full().px_2().py_1p5().child(card.child(heading).children(rows)).into_any_element()
    });
    (open, card)
  }

  /// The files of one commit, one row each.
  fn commit_file_rows(&self, id: &str, files: &[ws_git::Change], cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // After a click on a file, the one the main area shows stays marked. Only the shown commit has one: another commit may have changed
    // the same path.
    let shown = (self.commit_file_chosen && self.selected_commit.as_deref() == Some(id))
      .then(|| self.commit_view.read(cx).selected_file().map(std::path::Path::to_path_buf))
      .flatten();
    files
      .iter()
      .map(|change| {
        let name = change.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = change.path.parent().map(|parent| parent.display().to_string()).unwrap_or_default();
        let (commit, file) = (id.to_string(), change.path.clone());
        let selected = shown.as_ref() == Some(&change.path);
        h_flex()
          .id(SharedString::from(format!("graph-file-{id}-{}", change.path.display())))
          .test_support()
          .h(ROW_HEIGHT)
          .w_full()
          .min_w_0()
          .overflow_hidden()
          .pl_2()
          .pr_3()
          .gap_1p5()
          .items_center()
          .cursor_pointer()
          // Colored as a chosen row of the Changes list: blue, and a little deeper under the pointer.
          .when(selected, |row| row.bg(palette.selected))
          .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
          .child(crate::file_icons::render(&change.path, cx))
          .child(Label::new(name).min_w_0().truncate())
          .child(Label::new(folder).flex_1().min_w_0().text_xs().text_color(muted).truncate())
          .child(
            div()
              .flex_none()
              .text_xs()
              .font_weight(FontWeight::BOLD)
              .text_color(crate::components::kind_color(change.kind, &palette))
              .child(change.kind.mark()),
          )
          .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            // A double click opens the file itself, in the editor with the Explorer; one click shows what the commit did to it.
            if event.click_count() >= 2 {
              this.open_change_in_editor(&file, window, cx);
            } else {
              this.open_commit_file(commit.clone(), file.clone(), cx);
            }
          }))
          .into_any_element()
      })
      .collect()
  }
}
