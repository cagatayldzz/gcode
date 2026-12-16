//! The commit graph dialog: every branch's commits with their lanes, in a list that draws only the rows in view, with a star to
//! bookmark a commit and a switch to show the bookmarked ones only.

use super::*;
use crate::theme::FONT_SIZE_SM;
use std::ops::Range;
use ws_git::GraphRow;

/// The height of a row and the width of one lane.
const ROW_HEIGHT: Pixels = px(28.);
const LANE_WIDTH: Pixels = px(12.);

/// Lanes beyond this are drawn over the last one, so a wide history still leaves room for the text.
const SHOWN_LANES: usize = 12;

/// The content of the dialog.
pub(crate) struct CommitGraph {
  root: PathBuf,
  workspace: WeakEntity<Workspace>,
  rows: Rc<Vec<GraphRow>>,
  /// Only the bookmarked commits are listed, without lanes.
  bookmarks_only: bool,
}

impl CommitGraph {
  /// The indices of the rows that are listed.
  fn listed(&self, cx: &App) -> Vec<usize> {
    let bookmarks = self.workspace.read_with(cx, |workspace, _| workspace.projects.bookmarks(&self.root).to_vec()).unwrap_or_default();
    (0..self.rows.len()).filter(|&index| !self.bookmarks_only || bookmarks.contains(&self.rows[index].info.id)).collect()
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
          .child(Label::new(format!("{} · {} · {when}", row.info.short, row.info.author)).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          .child(
            Button::new(SharedString::from(format!("graph-bookmark-{}", row.info.id)))
              .ghost()
              .xsmall()
              .label(if bookmarked { "★" } else { "☆" })
              .tooltip(if bookmarked { "Remove bookmark" } else { "Bookmark this commit" })
              .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let (root, id) = (this.root.clone(), mark.clone());
                let _ = this.workspace.update(cx, |workspace, cx| workspace.set_bookmark(&root, &id, !bookmarked, cx));
                cx.notify();
              })),
          )
          .on_click(cx.listener(move |this, _, window, cx| {
            let id = select.clone();
            let _ = this.workspace.update(cx, |workspace, cx| workspace.select_commit(id, cx));
            window.close_dialog(cx);
          }))
          .into_any_element()
      })
      .collect()
  }
}

/// The lanes of one row: the lines through it and the commit's dot.
fn lane_drawing(lane: usize, edges: Vec<ws_git::Edge>, lanes: usize, palette: crate::theme::Colors) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, _, window, _| {
      let x = |lane: usize| bounds.origin.x + LANE_WIDTH * (lane.min(SHOWN_LANES - 1) as f32 + 0.5);
      let (top, middle, bottom) = (bounds.origin.y, bounds.origin.y + bounds.size.height / 2., bounds.origin.y + bounds.size.height);
      let colored = [palette.new, palette.modified, palette.renamed, palette.conflicted, palette.deleted];
      for edge in &edges {
        let (from_y, to_y) = if edge.upper { (top, middle) } else { (middle, bottom) };
        // A line takes the color of the lane it runs towards or came from, so it keeps one color along its way.
        let color = colored[if edge.upper { edge.from } else { edge.to } % colored.len()];
        let mut path = PathBuilder::stroke(px(1.5));
        path.move_to(point(x(edge.from), from_y));
        path.line_to(point(x(edge.to), to_y));
        if let Ok(path) = path.build() {
          window.paint_path(path, color);
        }
      }
      let dot = Bounds::centered_at(point(x(lane), middle), size(px(7.), px(7.)));
      window.paint_quad(fill(dot, colored[lane % colored.len()]).corner_radii(px(3.5)));
    },
  )
  .w(LANE_WIDTH * lanes as f32)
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
      .child(h_flex().gap_2().child(Label::new("Bookmarked only")).child(Switch::new("graph-bookmarks-only").checked(self.bookmarks_only).on_click(
        cx.listener(|this, value: &bool, _, cx| {
          this.bookmarks_only = *value;
          cx.notify();
        }),
      )))
      .child(if count == 0 {
        Label::new(if self.bookmarks_only { "No bookmarked commits." } else { "No commits yet." }).text_color(muted).into_any_element()
      } else {
        div().flex_1().min_h_0().child(list).into_any_element()
      })
  }
}

impl Workspace {
  /// Read the graph away from the interface thread and show it.
  pub(super) fn show_commit_graph(&mut self, _: &crate::ShowCommitGraph, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure("Open a Git project to see its commit graph."), cx);
      return;
    };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::graph(&root, ws_git::GRAPH_LIMIT) }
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
            let graph = cx.new(|_| CommitGraph { root, workspace, rows: Rc::new(rows), bookmarks_only: false });
            window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title("Commit graph").width(px(760.)).p_5().child(graph.clone()));
          }
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    })
    .detach();
  }

  /// Bookmark a commit of a project or take the bookmark away, and save the list.
  pub(super) fn set_bookmark(&mut self, root: &Path, commit: &str, bookmarked: bool, cx: &mut Context<Self>) {
    self.projects.set_bookmark(root, commit, bookmarked);
    self.persist_projects();
    cx.notify();
  }
}
