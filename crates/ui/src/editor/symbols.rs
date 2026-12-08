//! Derives file outline entries and scopes from the same Tree-sitter grammars as syntax highlighting.

use super::*;
use gpui_kit::{base::input::RopeExt as _, component::highlighter::SyntaxHighlighter};

/// A named declaration and the logical lines of its scope.
#[derive(Clone)]
pub(crate) struct Symbol {
  pub name: SharedString,
  pub row: usize,
  pub end_row: usize,
  pub depth: usize,
}

/// Collect declarations in source order, recording nesting for the outline and breadcrumbs.
fn parse_symbols(language: &str, text: &Rope) -> (Arc<[Symbol]>, Vec<FoldRange>) {
  let mut parser = SyntaxHighlighter::new(language);
  if !parser.update(None, text, Some(Duration::from_millis(80))) {
    return (Arc::from([]), Vec::new());
  }
  let Some(tree) = parser.tree() else { return (Arc::from([]), Vec::new()) };
  let mut pending = vec![(tree.root_node(), 0)];
  let mut symbols = Vec::new();
  let mut jsx_closers = Vec::new();
  while let Some((node, depth)) = pending.pop() {
    // Declarations in different grammars use a named child, with separate kinds for methods and types.
    let declaration = matches!(
      node.kind(),
      "function_declaration"
        | "function_definition"
        | "function_item"
        | "generator_function_declaration"
        | "method_definition"
        | "method_declaration"
        | "class_declaration"
        | "class_definition"
        | "interface_declaration"
        | "type_alias_declaration"
        | "enum_declaration"
        | "struct_item"
        | "enum_item"
        | "trait_item"
        | "mod_item"
        | "impl_item"
        | "type_item"
    );
    let name = declaration.then(|| node.child_by_field_name("name").or_else(|| node.child_by_field_name("type"))).flatten();
    if let Some(name) = name {
      let label = text.slice(name.byte_range()).to_string();
      symbols.push(Symbol { name: label.into(), row: node.start_position().row, end_row: node.end_position().row, depth });
    }
    // Preserve a separate closing tag line when the element has content to fold.
    let tags = (node.kind() == "jsx_element").then(|| (node.child_by_field_name("open_tag"), node.child_by_field_name("close_tag")));
    if let Some((Some(open), Some(close))) = tags {
      let start = open.start_position().row;
      let end = close.start_position().row;
      let start_of_line = text.line_start_offset(end);
      if end > open.end_position().row + 1 && text.slice(start_of_line..close.start_byte()).chars().all(char::is_whitespace) {
        jsx_closers.push(FoldRange::new(start, end));
      }
    }
    let mut walk = node.walk();
    let count = pending.len();
    pending.extend(node.named_children(&mut walk).map(|child| (child, depth + usize::from(name.is_some()))));
    pending[count..].reverse();
  }
  (symbols.into(), jsx_closers)
}

impl EditorPanel {
  /// Debounce symbol indexing for a file and publish only results for the unchanged buffer.
  pub(super) fn schedule_symbols(&mut self, path: &Path, cx: &mut Context<Self>) {
    let Some(file) = self.files.get_mut(path) else { return };
    let text = file.state.read(cx).text().clone();
    let state = file.state.entity_id();
    let language = language_for(path);
    file.symbols = Arc::from([]);
    file.jsx_closers.clear();
    if language == "text" || text.len() as u64 > MAX_FILE_BYTES {
      file._symbol_task = None;
      return;
    }
    let path = path.to_path_buf();
    file._symbol_task = Some(cx.spawn(async move |panel, cx| {
      cx.background_executor().timer(Duration::from_millis(150)).await;
      let snapshot = text.clone();
      let (symbols, jsx_closers) = cx.background_executor().spawn(async move { parse_symbols(language, &snapshot) }).await;
      let _ = panel.update(cx, |panel, cx| {
        if let Some(file) = panel.files.get_mut(&path).filter(|file| file.state.entity_id() == state && file.state.read(cx).text() == &text) {
          file.symbols = symbols;
          file.jsx_closers = jsx_closers;
          folding::preserve_jsx_closers(&file.state, &file.jsx_closers, cx);
          cx.notify();
        }
      });
    }));
  }

  /// Read the indexed outline for the active editor document.
  pub(crate) fn active_symbols(&self) -> &[Symbol] {
    self.active_file().and_then(|path| self.files.get(path)).map_or(&[], |file| &file.symbols)
  }
}

/// Find the outer-to-inner named scopes containing a line.
pub(super) fn enclosing(symbols: &[Symbol], row: usize) -> impl Iterator<Item = &Symbol> {
  symbols.iter().take_while(move |symbol| symbol.row <= row).filter(move |symbol| row <= symbol.end_row)
}
