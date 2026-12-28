//! The History view of the Git tab: the branch's commits on their lanes, grouped by age, searchable and narrowed to those not pushed,
//! each one unfolding into the files it changed.

use super::commit_graph::{lane_drawing, lane_lines, ROW_HEIGHT};
use super::*;
use crate::history_rows::{history_rows, HistoryRow, NOT_PUSHED};
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf, trn};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::{list, ListAlignment, ListState};

/// The height of a commit's row: its message over who made it and when.
const COMMIT_ROW_HEIGHT: Pixels = px(52.);

/// How far beyond the view rows are built, so that scrolling does not show gaps.
const HISTORY_OVERDRAW: Pixels = px(200.);

/// The History list as it is drawn: computed when the history or the search changes, never while drawing.
pub(super) struct HistoryList {
  rows: Vec<HistoryRow>,
  /// The lane and edges of every commit of the history.
  placed: Vec<(usize, Vec<ws_git::Edge>)>,
  lanes: usize,
  /// A search or a filter narrows the rows, which then have no lanes.
  narrowed: bool,
  /// How many commits are not pushed.
  unpushed: usize,
  /// The newest commit the remote has.
  published: Option<usize>,
  /// Builds and measures only the rows in view.
  list: ListState,
}

impl Default for HistoryList {
  /// An empty list, filled by `rebuild_history`.
  fn default() -> Self {
    Self {
      rows: Vec::new(),
      placed: Vec::new(),
      lanes: 1,
      narrowed: false,
      unpushed: 0,
      published: None,
      list: ListState::new(0, ListAlignment::Top, HISTORY_OVERDRAW).with_uniform_item_height(COMMIT_ROW_HEIGHT),
    }
  }
}

/// What is known about the files of one commit that was opened in the graph.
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
    let links: Vec<(&str, Vec<&str>)> =
      self.history.iter().map(|commit| (commit.id.as_str(), commit.parents.iter().map(String::as_str).collect())).collect();
    let placed = ws_git::lay_out(&links);
    let query = self.history_filter.read(cx).value().trim().to_lowercase();
    let unpushed = self.history.iter().filter(|commit| commit.unpushed).count();
    // Pushing the last local commit leaves nothing to narrow to, so the filter lets go by itself.
    let only_local = self.history_unpushed_only && unpushed > 0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    let rows = history_rows(&self.history, &query, only_local, now);
    let more = self.history.len() >= self.history_limit;
    let list = &mut self.history_list;
    list.lanes = placed.iter().map(|(lane, _)| lane + 1).max().unwrap_or(1);
    list.placed = placed;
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

  /// One item of the History list: a commit with its heading and files or, after the last commit, the button for the next page.
  fn history_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let Some(&HistoryRow { index, heading }) = self.history_list.rows.get(ix) else {
      // A button of its own under the last commit: the next page is read only when it is pressed.
      return div()
        .w_full()
        .p_3()
        .child(
          Button::new("history-more")
            .outline()
            .small()
            .w_full()
            .label(trf("graphLoadHistoryPage", &[&HISTORY_PAGE]))
            .on_click(cx.listener(|this, _, _, cx| this.load_more_history(cx))),
        )
        .into_any_element();
    };
    let Some(commit) = self.history.get(index) else { return div().into_any_element() };
    let history = &self.history_list;
    let (narrowed, unpushed, lanes) = (history.narrowed, history.unpushed, history.lanes);
    let (lane, edges) = history.placed.get(index).cloned().unwrap_or_default();
    // Where the remote's branch stands, which only a branch with an upstream has.
    let published = history.published.filter(|_| self.git.as_ref().and_then(|git| git.sync.as_ref()).is_some_and(|sync| sync.upstream));
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let (lane, edges, lanes) = if narrowed { (0, Vec::new(), 1) } else { (lane, edges, lanes) };
    // What still has to be pushed comes under a heading of its own; the rest under the stretch of time it falls in.
    let heading = heading.map(|heading| {
      let (text, color) = if commit.unpushed {
        (trf("graphNotPushedUnpushed2", &[&tr(NOT_PUSHED), &unpushed]), palette.modified)
      } else {
        (heading.to_string(), muted)
      };
      div().w_full().px_3().pt_2().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(color).child(text)
    });
    // The lines that leave this row downwards go on past its files.
    let below: Vec<usize> = edges.iter().filter(|edge| !edge.upper).map(|edge| edge.to).collect();
    let head = index == 0;
    let selected = self.commit_row_selected(&commit.id);
    let id = commit.id.clone();
    let summary = SharedString::from(commit.summary.clone());
    let detail = SharedString::from(format!(
      "{} · {} · {}{}",
      commit.short,
      commit.author,
      ago_long(commit.time),
      if commit.unpushed { tr("graphNotPushedYet") } else { "" }
    ));
    let tip_summary = summary.clone();
    // One commit as two lines: the message with the short hash, then who made it, when, and the marks it carries (the checked-out
    // branch, a tag, the place the remote has reached). One that is not pushed is tinted and has an arrow before its hash.
    let waiting = commit.unpushed;
    let row = h_flex()
      .id(SharedString::from(format!("commit-{}", commit.id)))
      .test_support()
      .h(COMMIT_ROW_HEIGHT)
      .w_full()
      .min_w_0()
      .group("commit-row")
      .pl_2()
      .pr_4()
      .gap_2()
      .items_center()
      .cursor_pointer()
      .when(waiting, |row| row.bg(palette.modified.opacity(0.08)))
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(lane_drawing(lane, edges, lanes, head, COMMIT_ROW_HEIGHT, palette))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_0p5()
          .child(
            h_flex()
              .min_w_0()
              .gap_2()
              .items_center()
              .child(
                div()
                  .flex_1()
                  .min_w_0()
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis()
                  .font_weight(if head { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                  .child(summary),
              )
              .when(waiting, |line| line.child(Icon::empty().path("icons/arrow-up.svg").size_3p5().flex_none().text_color(palette.modified)))
              .child(
                div()
                  .flex_none()
                  .font_family(cx.theme().mono_font_family.clone())
                  .text_xs()
                  .text_color(muted)
                  .group_hover("commit-row", |hash| hash.text_color(cx.theme().foreground))
                  .child(commit.short.clone()),
              ),
          )
          .child(
            h_flex()
              .min_w_0()
              .gap_1p5()
              .items_center()
              .text_xs()
              .text_color(muted)
              .child(
                gpui_kit::component::avatar::Avatar::new()
                  .name(commit.author.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>())
                  .xsmall(),
              )
              .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!(
                "{} · {}",
                commit.author,
                ago_long(commit.time)
              )))
              .child(div().flex_1())
              .children(commit.tags.iter().take(1).map(|tag| {
                div()
                  .flex_none()
                  .max_w_24()
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis()
                  .px_1p5()
                  .rounded_md()
                  .bg(palette.hover)
                  .child(tag.clone())
              }))
              .children(self.git.as_ref().filter(|_| head).map(|git| {
                h_flex()
                  .flex_none()
                  .max_w_32()
                  .px_1p5()
                  .gap_1()
                  .items_center()
                  .rounded_md()
                  .bg(palette.accent)
                  .text_color(palette.on_accent)
                  .child(Icon::empty().path("icons/git-branch.svg").size_3().flex_none())
                  .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(git.branch.clone()))
              }))
              .when(published == Some(index), |row| {
                row.child(Icon::empty().path("icons/cloud.svg").size_3p5().flex_none().text_color(palette.modified))
              }),
          ),
      )
      .tooltip(move |window, cx| {
        let (summary, detail) = (tip_summary.clone(), detail.clone());
        Tooltip::element(move |_, cx| {
          v_flex().max_w_80().gap_1().child(summary.clone()).child(div().text_xs().text_color(cx.theme().muted_foreground).child(detail.clone()))
        })
        .build(window, cx)
      })
      // A click shows the commit and unfolds its files; another one folds them.
      .on_click(cx.listener(move |this, _, _, cx| {
        this.select_commit(id.clone(), cx);
        this.toggle_commit_files(id.clone(), cx);
      }))
      .native_context_menu(self.commit_menu(commit, cx), cx);
    let entry = self.commit_files.get(&commit.id);
    let files = entry.and_then(|entry| entry.files.clone()).map(|files| {
      let heading = self.commit_files_heading(files.len(), cx);
      std::iter::once(heading).chain(self.commit_file_rows(&commit.id, &files, lanes, &below, cx)).collect::<Vec<_>>()
    });
    // An unfolded commit and its files are one block: tinted, with a line under it, so that the files are not taken for commits.
    let unfolded = entry.is_some_and(|entry| entry.open);
    v_flex()
      .flex_none()
      .w_full()
      .min_w_0()
      .border_b_1()
      // A faint line between commits; an unfolded one gets the full line.
      .border_color(palette.border.opacity(0.4))
      .when(unfolded, |block| block.bg(crate::theme::raised(palette.surface_alt, cx)).border_color(palette.border))
      .children(heading)
      .child(row)
      .child(
        Collapsible::new()
          .w_full()
          .motion_id(SharedString::from(format!("commit-fold-{}", commit.id)))
          .open(entry.is_some_and(|entry| entry.open))
          .content(v_flex().w_full().min_w_0().children(files.into_iter().flatten())),
      )
      .into_any_element()
  }

  /// What unfolds under a commit of the branch comparison, and whether it is open: its files on a card set in from the row, so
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
      // No lanes here: the comparison draws no graph, so the rows start at the edge of the card.
      let rows = self.commit_file_rows(id, &files, 0, &[], cx);
      let card = v_flex().w_full().min_w_0().overflow_hidden().rounded_md().border_1().border_color(palette.border);
      div().w_full().px_2().py_1p5().child(card.child(heading).children(rows)).into_any_element()
    });
    (open, card)
  }

  /// The line over an unfolded commit's files: how many there are.
  fn commit_files_heading(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
    h_flex()
      .h(ROW_HEIGHT)
      .w_full()
      .pl_8()
      .pr_2()
      .items_center()
      .text_xs()
      .text_color(cx.theme().muted_foreground)
      .child(trn(count, "commonFile2", "commonFiles"))
      .into_any_element()
  }

  /// The files of one commit under its row, beside the lines that go on to the commits below.
  fn commit_file_rows(&self, id: &str, files: &[ws_git::Change], lanes: usize, below: &[usize], cx: &mut Context<Self>) -> Vec<AnyElement> {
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
          .child(lane_lines(below.to_vec(), lanes, palette))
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
