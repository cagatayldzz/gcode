//! The structured viewers: a JSON document as a tree that folds, CSV and TSV as a table that follow the unsaved text, and a
//! binary file as read-only hexadecimal rows. Only the rows in view are built.

use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    input::EditorState,
    label::Label,
    list::ListItem,
    tree::{tree, TreeItem, TreeState},
    v_flex, ActiveTheme as _,
  },
  *,
};
use std::{ops::Range, sync::Arc, time::Duration};
use ws_index::structured::{self, Format, Node, Table, Tree};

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

/// The entries from `next` on that stand `depth` deep, each with what is under it. An entry is named by its number in the list.
fn tree_items(nodes: &[Node], next: &mut usize, depth: usize) -> Vec<TreeItem> {
  let mut items = Vec::new();
  while let Some(node) = nodes.get(*next).filter(|node| node.depth == depth) {
    let id = next.to_string();
    *next += 1;
    let item = TreeItem::new(id, node.key.clone()).folder(node.branch).expanded(true);
    items.push(item.children(tree_items(nodes, next, depth + 1)));
  }
  items
}

/// The tree or table of one text buffer.
pub(crate) struct StructuredView {
  editor: Entity<EditorState>,
  format: Format,
  content: Content,
  /// The Kit's tree, which keeps what is folded, what is selected and where it is scrolled.
  tree: Entity<TreeState>,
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
    let tree = cx.new(|cx| TreeState::new(cx));
    let mut this = Self { editor, format, content: Content::Reading, tree, _read: Task::ready(()), _observe: observe };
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
        // Entry numbers belong to the old text, so the tree is filled anew, with everything open.
        if let Content::Tree(tree) = &content {
          let items = tree_items(&tree.nodes, &mut 0, 0);
          this.tree.update(cx, |state, cx| state.set_items(items, cx));
        }
        this.content = content;
        cx.notify();
      });
    });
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
      Content::Reading => (note(tr("commonReading").into()).into_any_element(), false),
      Content::Failed(message) => (note(message.clone()).into_any_element(), false),
      Content::Tree(read) => {
        let view = cx.entity();
        let rows = tree(&self.tree, move |row, entry, _, _, cx| {
          let palette = colors(cx);
          let item = ListItem::new(row).py_0().px_3();
          let Content::Tree(tree) = &view.read(cx).content else { return item };
          let Some(node) = entry.item().id.parse::<usize>().ok().and_then(|index| tree.nodes.get(index)) else { return item };
          let marker = match (node.branch, entry.is_expanded()) {
            (false, _) => " ",
            (true, false) => "▸",
            (true, true) => "▾",
          };
          let Some(number) = entry.item().id.parse::<usize>().ok() else { return item };
          item.child(
            div()
              .id(("json-node", number))
              .test_support()
              .flex()
              .gap_2()
              .whitespace_nowrap()
              .child(div().w(rems(0.875 * entry.depth() as f32)).flex_none())
              .child(div().w_3().flex_none().text_color(palette.text_secondary).child(marker))
              .when(!node.key.is_empty(), |line| line.child(div().font_weight(FontWeight::MEDIUM).child(node.key.clone())))
              .child(div().text_color(palette.text_secondary).child(node.value.clone())),
          )
        });
        (rows.into_any_element(), read.truncated)
      }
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
      .children(truncated.then(|| note(tr("structuredViewOnlyBeginning").into())))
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
      trf("structuredViewReadOnly", &[&(self.bytes.len() / 1024), &self.size])
    } else {
      trf("structuredViewReadOnlyBytes", &[&self.size])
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
