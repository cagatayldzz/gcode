//! The structured viewers: a JSON document as a tree that folds, CSV and TSV as a table that follow the unsaved text, and a
//! binary file as read-only hexadecimal rows. Only the rows in view are built.

use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{input::EditorState, label::Label, v_flex, ActiveTheme as _},
  *,
};
use std::{collections::HashSet, ops::Range, sync::Arc, time::Duration};
use ws_index::structured::{self, Format, Table, Tree};

/// How long typing pauses before the text is read again.
const READ_DELAY: Duration = Duration::from_millis(300);

/// The width of a table cell.
const CELL_WIDTH: Pixels = px(180.);

/// What the text was read into.
enum Content {
  Reading,
  Tree(Tree),
  Table(Table),
  Failed(SharedString),
}

/// The tree or table of one text buffer.
pub(crate) struct StructuredView {
  editor: Entity<EditorState>,
  format: Format,
  content: Content,
  /// The tree entries the user closed, by index.
  closed: HashSet<usize>,
  /// The tree entries shown: all but those under a closed one.
  visible: Vec<usize>,
  _read: Task<()>,
  _observe: Subscription,
}

impl StructuredView {
  /// Read the buffer and read it again after each change.
  pub(crate) fn new(editor: Entity<EditorState>, format: Format, cx: &mut Context<Self>) -> Self {
    let mut text = editor.read(cx).text().clone();
    let observe = cx.observe(&editor, move |this, editor, cx| {
      // The editor also reports cursor and scroll changes; only new text is read again.
      let now = editor.read(cx).text().clone();
      if now != text {
        text = now;
        this.read(READ_DELAY, cx);
      }
    });
    let mut this =
      Self { editor, format, content: Content::Reading, closed: HashSet::new(), visible: Vec::new(), _read: Task::ready(()), _observe: observe };
    this.read(Duration::ZERO, cx);
    this
  }

  /// Parse the text off the interface thread; a newer read replaces a waiting one.
  fn read(&mut self, delay: Duration, cx: &mut Context<Self>) {
    let (editor, format) = (self.editor.clone(), self.format);
    self._read = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(delay).await;
      let text = editor.read_with(cx, |editor, _| editor.text().to_string());
      let content = cx
        .background_executor()
        .spawn(async move {
          match format {
            Format::Json => structured::json_tree(&text).map(Content::Tree),
            Format::Table(delimiter) => structured::table(&text, delimiter).map(Content::Table),
          }
          .unwrap_or_else(|message| Content::Failed(message.into()))
        })
        .await;
      let _ = this.update(cx, |this, cx| {
        this.content = content;
        // Entry numbers belong to the old text.
        this.closed.clear();
        this.show_visible();
        cx.notify();
      });
    });
  }

  /// Work out which tree entries are shown.
  fn show_visible(&mut self) {
    self.visible.clear();
    let Content::Tree(tree) = &self.content else { return };
    // Entries deeper than a closed one are skipped until the tree returns to its depth.
    let mut hidden_below = usize::MAX;
    for (index, node) in tree.nodes.iter().enumerate() {
      if node.depth > hidden_below {
        continue;
      }
      hidden_below = if self.closed.contains(&index) { node.depth } else { usize::MAX };
      self.visible.push(index);
    }
  }

  /// Open or close a tree entry.
  fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
    if !self.closed.remove(&index) {
      self.closed.insert(index);
    }
    self.show_visible();
    cx.notify();
  }

  /// The tree rows of a range of the shown entries.
  fn tree_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let Content::Tree(tree) = &self.content else { return Vec::new() };
    self
      .visible
      .get(range)
      .into_iter()
      .flatten()
      .map(|&index| {
        let node = &tree.nodes[index];
        let marker = match (node.branch, self.closed.contains(&index)) {
          (false, _) => " ",
          (true, true) => "▸",
          (true, false) => "▾",
        };
        let row = div()
          .id(("json-node", index))
          .w_full()
          .flex()
          .gap_2()
          .px_3()
          .whitespace_nowrap()
          .child(div().w(px(14. * node.depth as f32)).flex_none())
          .child(div().w_3().flex_none().text_color(palette.text_secondary).child(marker))
          .when(!node.key.is_empty(), |row| row.child(div().font_weight(FontWeight::MEDIUM).child(node.key.clone())))
          .child(div().text_color(palette.text_secondary).child(node.value.clone()));
        if node.branch {
          row
            .cursor_pointer()
            .hover(|row| row.bg(palette.hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
            .into_any_element()
        } else {
          row.into_any_element()
        }
      })
      .collect()
  }

  /// The table rows of a range; the first row of the file is its header.
  fn table_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let Content::Table(table) = &self.content else { return Vec::new() };
    let start = range.start;
    table
      .rows
      .get(range)
      .into_iter()
      .flatten()
      .enumerate()
      .map(|(offset, cells)| {
        div()
          .flex()
          .border_b_1()
          .border_color(palette.border)
          .when(start + offset == 0, |row| row.font_weight(FontWeight::SEMIBOLD).bg(palette.surface))
          .children(cells.iter().map(|cell| div().w(CELL_WIDTH).flex_none().px_2().truncate().child(cell.replace('\n', " "))))
          .into_any_element()
      })
      .collect()
  }
}

impl Render for StructuredView {
  /// The tree or table, or why there is none.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let note = |text: SharedString| Label::new(text).p_3().text_size(FONT_SIZE_SM).text_color(palette.text_secondary);
    let (body, truncated) = match &self.content {
      Content::Reading => (note(tr("Reading…").into()).into_any_element(), false),
      Content::Failed(message) => (note(message.clone()).into_any_element(), false),
      Content::Tree(tree) => (
        uniform_list("json-tree", self.visible.len(), cx.processor(|this, range, _, cx| this.tree_rows(range, cx))).size_full().into_any_element(),
        tree.truncated,
      ),
      Content::Table(table) => {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or_default();
        let list = uniform_list("table-rows", table.rows.len(), cx.processor(|this, range, _, cx| this.table_rows(range, cx))).size_full();
        let wide = div().w(CELL_WIDTH * columns as f32).h_full().child(list);
        (div().id("table-scroll").size_full().overflow_x_scroll().child(wide).into_any_element(), table.truncated)
      }
    };
    v_flex()
      .size_full()
      .font_family(cx.theme().mono_font_family.clone())
      .text_size(FONT_SIZE_SM)
      .children(truncated.then(|| note(tr("Only the beginning is shown: the file is over the viewer's limit.").into())))
      .child(div().flex_1().min_h_0().child(body))
  }
}

/// The first bytes of a binary file as hexadecimal rows. It cannot be edited.
pub(crate) struct HexView {
  bytes: Arc<Vec<u8>>,
  /// The size of the whole file.
  size: u64,
}

impl HexView {
  /// Show bytes already read from the file.
  pub(crate) fn new(bytes: Vec<u8>, size: u64) -> Self {
    Self { bytes: Arc::new(bytes), size }
  }
}

impl Render for HexView {
  /// A line saying what is shown, then the rows in view.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let note = if (self.bytes.len() as u64) < self.size {
      trf("Read-only. The first {} KB of {} bytes.", &[&(self.bytes.len() / 1024), &self.size])
    } else {
      trf("Read-only. {} bytes.", &[&self.size])
    };
    let bytes = self.bytes.clone();
    let rows = uniform_list("hex-rows", self.bytes.len().div_ceil(16), move |range, _, _| {
      range.map(|row| div().px_3().whitespace_nowrap().child(structured::hex_line(&bytes, row))).collect()
    });
    v_flex()
      .size_full()
      .font_family(cx.theme().mono_font_family.clone())
      .text_size(FONT_SIZE_SM)
      .child(Label::new(note).p_3().text_color(palette.text_secondary))
      .child(div().flex_1().min_h_0().child(rows.size_full()))
  }
}
