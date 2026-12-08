//! Decodes the TypeScript language server's relative semantic tokens.

use serde_json::Value;
use std::ops::Range;

/// A semantic color role mapped to the editor's existing syntax palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolRole {
  Function,
  Constant,
  Property,
  Entity,
}

/// A symbol's role and UTF-8 byte range in the exact document sent to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticToken {
  pub range: Range<usize>,
  pub role: SymbolRole,
}

/// Token types the editor can classify in addition to its syntax highlighting.
pub(super) const TOKEN_TYPES: &[&str] =
  &["class", "enum", "interface", "namespace", "type", "typeParameter", "parameter", "variable", "property", "enumMember", "function", "method"];

/// Modifier names advertised to servers that tailor their legend to the client.
pub(super) const TOKEN_MODIFIERS: &[&str] = &["declaration", "readonly", "defaultLibrary"];

/// Describes the server's token indices and which ones have editor colors.
#[derive(Clone)]
pub(super) struct Legend {
  roles: Vec<String>,
  readonly: u32,
  default_library: u32,
}

impl Legend {
  /// Read the server's legend only when it supports complete document requests.
  pub(super) fn from_provider(provider: &Value) -> Option<Self> {
    if provider["full"] != true && !provider["full"].is_object() {
      return None;
    }
    let legend = &provider["legend"];
    let roles = serde_json::from_value(legend["tokenTypes"].clone()).ok()?;
    let modifier_mask = |name: &str| {
      legend["tokenModifiers"]
        .as_array()
        .and_then(|modifiers| modifiers.iter().take(32).position(|modifier| modifier == name))
        .map_or(0, |bit| 1 << bit)
    };
    Some(Self { roles, readonly: modifier_mask("readonly"), default_library: modifier_mask("defaultLibrary") })
  }

  /// Classify semantic entities that should override the existing syntax color.
  fn role(&self, index: usize, modifiers: u32) -> Option<SymbolRole> {
    match self.roles.get(index)?.as_str() {
      "function" | "method" => Some(SymbolRole::Function),
      "variable" | "property" if modifiers & self.readonly != 0 => Some(SymbolRole::Constant),
      "enumMember" => Some(SymbolRole::Constant),
      "class" | "type" if modifiers & self.default_library != 0 => Some(SymbolRole::Constant),
      "class" | "enum" | "interface" | "namespace" | "type" | "typeParameter" | "parameter" => Some(SymbolRole::Entity),
      "property" => Some(SymbolRole::Property),
      _ => None,
    }
  }

  /// Convert relative UTF-16 coordinates to byte ranges, scanning each source line at most once.
  pub(super) fn decode(&self, text: &str, result: &Value) -> Vec<SemanticToken> {
    let Some(data) = result["data"].as_array() else { return Vec::new() };
    let mut tokens = Vec::new();
    let mut lines = text.split_inclusive('\n');
    let mut line = lines.next().unwrap_or_default();
    let mut line_start = 0;
    let mut column = 0usize;
    let mut cursor = LineCursor::new(line);
    for entry in data.as_chunks::<5>().0.iter().take(100_000) {
      let [Some(down), Some(across), Some(length), Some(kind), Some(modifiers)] =
        std::array::from_fn(|index| entry[index].as_u64().and_then(|value| u32::try_from(value).ok()))
      else {
        break;
      };
      // Accumulate coordinates even for tokens that have no semantic color.
      if down > 0 {
        for _ in 0..down {
          line_start += line.len();
          let Some(next) = lines.next() else { return tokens };
          line = next;
        }
        cursor = LineCursor::new(line);
        column = across as usize;
      } else {
        column += across as usize;
      }
      let Some(role) = self.role(kind as usize, modifiers) else { continue };
      let Some(start) = cursor.byte_at(column) else { continue };
      let Some(end) = cursor.byte_at(column + length as usize) else { continue };
      if start < end {
        tokens.push(SemanticToken { range: line_start + start..line_start + end, role });
      }
    }
    tokens
  }
}

/// Tracks UTF-16 and UTF-8 boundaries while walking one source line.
struct LineCursor<'a> {
  rest: &'a str,
  column: usize,
  byte: usize,
}

impl<'a> LineCursor<'a> {
  /// Start at column zero and exclude the line terminator from token ranges.
  fn new(line: &'a str) -> Self {
    let line = line.strip_suffix('\n').unwrap_or(line);
    Self { rest: line.strip_suffix('\r').unwrap_or(line), column: 0, byte: 0 }
  }

  /// Find a forward position without splitting a Unicode scalar or crossing a line boundary.
  fn byte_at(&mut self, column: usize) -> Option<usize> {
    while self.column < column {
      let character = self.rest.chars().next()?;
      if self.column + character.len_utf16() > column {
        return None;
      }
      self.column += character.len_utf16();
      self.byte += character.len_utf8();
      self.rest = &self.rest[character.len_utf8()..];
    }
    (self.column == column).then_some(self.byte)
  }
}
