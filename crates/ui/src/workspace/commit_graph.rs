//! The commit graph dialog: every branch's commits with their lanes, in a list that draws only the rows in view, with a star to
//! bookmark a commit and a switch to show the bookmarked ones only.

use super::*;
use crate::strings::{tr, trf};
use crate::theme::FONT_SIZE_SM;
use std::ops::Range;
use ws_git::GraphRow;

/// The height of a row and the width of one lane.
pub(super) const ROW_HEIGHT: Pixels = px(28.);
const LANE_WIDTH: Pixels = px(8.);

/// Lanes beyond this are drawn over the last one, so a wide history still leaves room for the text.
const SHOWN_LANES: usize = 6;

/// How many commits the dialog reads at first and each time more are asked for, up to `GRAPH_LIMIT`.
const GRAPH_PAGE: usize = 500;

/// The content of the dialog.
pub(crate) struct CommitGraph {
  root: PathBuf,
  workspace: WeakEntity<Workspace>,
  rows: Rc<Vec<GraphRow>>,
  /// Only the bookmarked commits are listed, without lanes.
  bookmarks_only: bool,
  /// How many commits were asked for so far.
  limit: usize,
  /// A longer read while it is under way, owned here so that closing the dialog drops it.
  task: Option<Task<()>>,
}

impl CommitGraph {
  /// The indices of the rows that are listed.
  fn listed(&self, cx: &App) -> Vec<usize> {
    let bookmarks = self.workspace.read_with(cx, |workspace, _| workspace.projects.bookmarks(&self.root).to_vec()).unwrap_or_default();
    (0..self.rows.len()).filter(|&index| !self.bookmarks_only || bookmarks.contains(&self.rows[index].info.id)).collect()
  }

  /// Reads the graph again with a higher limit. The rows already listed stay, also when the read fails.
  fn load_up_to(&mut self, limit: usize, window: &mut Window, cx: &mut Context<Self>) {
    let limit = limit.min(ws_git::GRAPH_LIMIT);
    if limit <= self.limit {
      return;
    }
    let root = self.root.clone();
    let work = cx.background_executor().spawn(async move { ws_git::graph(&root, limit) });
    // A newer, longer read replaces one that is still under way, which drops it.
    self.task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.task = None;
        match result {
          Ok(rows) => {
            this.rows = Rc::new(rows);
            this.limit = limit;
          }
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// The rows of a range of the listed commits.
  fn draw_rows(&mut self, listed: &[usize], range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let bookmarks = self.workspace.read_with(cx, |workspace, _| workspace.projects.bookmarks(&self.root).to_vec()).unwrap_or_default();
    let lanes = self.rows.iter().map(|row| row.lane + 1).max().unwrap_or(1).min(SHOWN_LANES);
    listed
      .get(range)
      .into_iter()
      .flatten()
      .map(|&index| {
        let row = &self.rows[index];
        let id = row.info.id.clone();
        let bookmarked = bookmarks.contains(&id);
        let (select, mark) = (id.clone(), id.clone());
        let when = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(row.info.time.max(0) as u64));
        h_flex()
          .id(SharedString::from(format!("graph-{id}")))
          .h(ROW_HEIGHT)
          .w_full()
          .gap_2()
          .px_2()
          .items_center()
          .cursor_pointer()
          .hover(|line| line.bg(palette.hover))
          .when(!self.bookmarks_only, |line| line.child(lane_drawing(row.lane, row.edges.clone(), lanes, palette)))
          .children(row.refs.iter().map(|name| div().flex_none().px_1p5().rounded_md().bg(palette.hover).text_size(FONT_SIZE_SM).child(name.clone())))
          .child(Label::new(row.info.summary.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
          .child(
            Label::new(trf("commitGraphWhen", &[&row.info.short, &row.info.author, &when]))
              .text_size(FONT_SIZE_SM)
              .text_color(palette.text_secondary),
          )
          .child(
            Button::new(SharedString::from(format!("graph-bookmark-{}", row.info.id)))
              .ghost()
              .xsmall()
              .label(if bookmarked { "★" } else { "☆" })
              .tooltip(if bookmarked { tr("graphRemoveBookmark") } else { tr("graphBookmarkCommit") })
              .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let (root, id) = (this.root.clone(), mark.clone());
                let _ = this.workspace.update(cx, |workspace, cx| workspace.set_bookmark(&root, &id, !bookmarked, cx));
                cx.notify();
              })),
          )
          .on_click(cx.listener(move |this, _, window, cx| {
            let id = select.clone();
            let _ = this.workspace.update(cx, |workspace, cx| {
              // The files view shows no commits.
              if workspace.git_view == GitView::Changes {
                workspace.set_git_view(GitView::Graph, cx);
              }
              workspace.select_commit(id, cx);
            });
            window.close_dialog(cx);
          }))
          .into_any_element()
      })
      .collect()
  }
}

/// The color of a lane; a line keeps it along its way.
fn lane_color(lane: usize, palette: crate::theme::Colors) -> Hsla {
  let colored = [palette.accent, palette.new, palette.modified, palette.renamed, palette.conflicted, palette.deleted];
  colored[lane % colored.len()]
}

/// The horizontal middle of a lane inside its drawing.
fn lane_x(bounds: Bounds<Pixels>, lane: usize) -> Pixels {
  bounds.origin.x + LANE_WIDTH * (lane.min(SHOWN_LANES - 1) as f32 + 0.5)
}

/// Draws one piece of a lane's line. A vertical piece, which is nearly all of them, is a thin filled box: far cheaper to draw than a
/// stroked path, which is built and tessellated again at every frame. Only a piece that changes lane is a path.
fn line(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, color: Hsla) {
  if from.x == to.x {
    let thickness = px(1.);
    window.paint_quad(fill(Bounds::new(point(from.x - thickness / 2., from.y.min(to.y)), size(thickness, (to.y - from.y).abs())), color));
    return;
  }
  let mut path = PathBuilder::stroke(px(1.));
  path.move_to(from);
  path.line_to(to);
  if let Ok(path) = path.build() {
    window.paint_path(path, color);
  }
}

/// The lanes of one row: the lines through it and the commit's dot.
fn lane_drawing(lane: usize, edges: Vec<ws_git::Edge>, lanes: usize, palette: crate::theme::Colors) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, _, window, _| {
      let (top, middle, bottom) = (bounds.origin.y, bounds.origin.y + bounds.size.height / 2., bounds.origin.y + bounds.size.height);
      for edge in &edges {
        let (from_y, to_y) = if edge.upper { (top, middle) } else { (middle, bottom) };
        // A line takes the color of the lane it runs towards or came from.
        let color = lane_color(if edge.upper { edge.from } else { edge.to }, palette);
        line(window, point(lane_x(bounds, edge.from), from_y), point(lane_x(bounds, edge.to), to_y), color);
      }
      let dot = Bounds::centered_at(point(lane_x(bounds, lane), middle), size(px(6.), px(6.)));
      window.paint_quad(fill(dot, lane_color(lane, palette)).corner_radii(px(3.)));
    },
  )
  .w(LANE_WIDTH * lanes.min(SHOWN_LANES) as f32)
  .h(ROW_HEIGHT)
  .flex_none()
}

impl Render for CommitGraph {
  /// The bookmark switch and the virtual list of commits.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let listed = Rc::new(self.listed(cx));
    let count = listed.len();
    let list = uniform_list("commit-graph-rows", count, cx.processor(move |this, range, _, cx| this.draw_rows(&listed, range, cx))).size_full();
    v_flex()
      .gap_2()
      .h(px(480.))
      .child(h_flex().gap_2().child(Label::new(tr("graphBookmarkedOnly"))).child(
        Switch::new("graph-bookmarks-only").accessibility_label(tr("graphBookmarkedOnly")).checked(self.bookmarks_only).on_click(cx.listener(
          |this, value: &bool, window, cx| {
            this.bookmarks_only = *value;
            // A bookmark can be on an old commit, so showing only them needs all the graph holds.
            if this.bookmarks_only {
              this.load_up_to(ws_git::GRAPH_LIMIT, window, cx);
            }
            cx.notify();
          },
        )),
      ))
      .child(if count == 0 {
        Label::new(if self.bookmarks_only { tr("graphNoBookmarked") } else { tr("graphNoCommitsYet") }).text_color(muted).into_any_element()
      } else {
        div().flex_1().min_h_0().child(list).into_any_element()
      })
      // A read that filled its limit may have more behind it.
      .when(self.rows.len() >= self.limit && self.limit < ws_git::GRAPH_LIMIT, |column| {
        column.child(
          crate::components::load_more_button("graph-more", tr("commonLoadMore"), self.task.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.load_up_to(this.limit + GRAPH_PAGE, window, cx))),
        )
      })
  }
}

impl Workspace {
  /// Read the graph away from the interface thread and show it.
  pub(super) fn show_commit_graph(&mut self, _: &crate::ShowCommitGraph, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("graphOpenGitProjectSee")), cx);
      return;
    };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::graph(&root, GRAPH_PAGE) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        // The project may have changed while the history was read.
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        match result {
          Ok(rows) => {
            let workspace = cx.entity().downgrade();
            let graph = cx.new(|_| CommitGraph { root, workspace, rows: Rc::new(rows), bookmarks_only: false, limit: GRAPH_PAGE, task: None });
            window.open_dialog(cx, move |dialog, _, _| {
              dialog.centered_modal().title(tr("commitGraphCommitGraph")).width(crate::components::MODAL_WIDE).p_5().child(graph.clone())
            });
          }
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    })
    .detach();
  }

  /// Bookmark a commit of a project or take the bookmark away, and save the list.
  pub(crate) fn set_bookmark(&mut self, root: &Path, commit: &str, bookmarked: bool, cx: &mut Context<Self>) {
    self.projects.set_bookmark(root, commit, bookmarked);
    self.persist_projects(cx);
    cx.notify();
  }
}
