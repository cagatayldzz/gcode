//! The built-in themes. Each is one JSON file in `themes/` with a light and a dark appearance, carried inside the program.

use super::{Colors, PaletteChoice};
use gpui_kit::{rgb, rgba, Hsla};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

/// The number of colors an appearance names: one for every field of [`Colors`].
const COLOR_COUNT: usize = 53;

/// A theme file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
  light: AppearanceFile,
  dark: AppearanceFile,
}

/// One appearance of a theme file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppearanceFile {
  /// Every color of the interface, by its name in [`Colors`].
  colors: BTreeMap<String, String>,
  /// Token colors of the code, for a theme that does not use the shared ones.
  syntax: Option<SyntaxFile>,
}

/// The four token colors a theme file can replace.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyntaxFile {
  keyword: String,
  function: String,
  string: String,
  comment: String,
}

/// One appearance, ready to draw with.
#[derive(Clone, Copy)]
pub(super) struct Appearance {
  pub colors: Colors,
  /// Keyword, function, string and comment colors as `0xrrggbb`.
  pub syntax: Option<[u32; 4]>,
}

/// The digits of a `#rrggbb` or `#rrggbbaa` value.
fn digits(value: &str) -> (u32, usize) {
  let digits = value.strip_prefix('#').filter(|digits| matches!(digits.len(), 6 | 8));
  let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok().map(|number| (number, digits.len())));
  number.unwrap_or_else(|| panic!("a built-in theme has the malformed color {value}"))
}

/// A color of a theme file, with its opacity when it names one.
fn color(value: &str) -> Hsla {
  match digits(value) {
    (number, 8) => rgba(number).into(),
    (number, _) => rgb(number).into(),
  }
}

impl AppearanceFile {
  /// Turn the written values into colors. The files are part of the program, so a mistake in one is a bug and panics; the
  /// contrast tests read every appearance.
  fn read(self) -> Appearance {
    assert_eq!(self.colors.len(), COLOR_COUNT, "a built-in theme does not name every color once");
    let mut colors = Colors::default();
    for (token, value) in &self.colors {
      *colors.slot(token).unwrap_or_else(|| panic!("a built-in theme names the unknown color {token}")) = color(value);
    }
    let syntax = self.syntax.map(|syntax| [syntax.keyword, syntax.function, syntax.string, syntax.comment].map(|value| digits(&value).0));
    Appearance { colors, syntax }
  }
}

/// Read one theme file into its light and dark appearances.
fn read(text: &str) -> [Appearance; 2] {
  let file: ThemeFile = serde_json::from_str(text).unwrap_or_else(|error| panic!("a built-in theme is not valid: {error}"));
  [file.light.read(), file.dark.read()]
}

/// One appearance of a theme. Colors are asked for while drawing, so each file is read only once.
pub(super) fn appearance(family: PaletteChoice, dark: bool) -> Appearance {
  /// Declare the once-read theme of one file.
  macro_rules! theme {
    ($file:literal) => {{
      static THEME: LazyLock<[Appearance; 2]> = LazyLock::new(|| read(include_str!(concat!("../../themes/", $file, ".json"))));
      THEME[usize::from(dark)]
    }};
  }
  match family {
    PaletteChoice::Own => theme!("own"),
    PaletteChoice::GitHub => theme!("github"),
    PaletteChoice::Carbon => theme!("carbon"),
    PaletteChoice::Vercel => theme!("vercel"),
    PaletteChoice::AzureDevOps => theme!("azure-devops"),
    PaletteChoice::GitLab => theme!("gitlab"),
  }
}
