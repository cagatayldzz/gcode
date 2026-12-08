//! The bundled Seti file icon definitions and filename associations.

use gpui_kit::{
  component::{h_flex, ActiveTheme as _, Icon},
  div, relative, rems, App, Div, Hsla, ParentElement as _, SharedString, Styled as _,
};
use serde::Deserialize;
use std::{collections::HashMap, path::Path, sync::LazyLock};

/// Resolve the bundled theme once, independently of which files are displayed.
static THEME: LazyLock<Option<IconTheme>> = LazyLock::new(|| {
  serde_json::from_str(include_str!("../assets/seti/icon-theme.json")).map_err(|error| eprintln!("Could not load file icons: {error}")).ok()
});

/// The shared name of the embedded icon font.
pub(crate) const FONT_FAMILY: &str = "seti";

/// The glyph and color keyed by an icon definition in the bundled theme.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconDefinition {
  font_character: String,
  font_color: Option<Hsla>,
}

/// The file associations for one theme appearance.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Associations {
  file: String,
  file_names: HashMap<String, String>,
  file_extensions: HashMap<String, String>,
  language_ids: HashMap<String, String>,
}

/// The base associations and the appearance-specific overrides share one icon font.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconTheme {
  icon_definitions: HashMap<String, IconDefinition>,
  #[serde(flatten)]
  dark: Associations,
  light: Associations,
}

/// Resolve a file using the exact name, longest matching extension, language and then the default glyph.
pub(crate) fn for_path(path: &Path, dark: bool) -> Option<(SharedString, Option<Hsla>)> {
  let theme = THEME.as_ref()?;
  let name = path.file_name()?.to_str()?.to_ascii_lowercase();
  let base = &theme.dark;
  let appearance = if dark { base } else { &theme.light };
  let id = appearance
    .file_names
    .get(&name)
    .or_else(|| base.file_names.get(&name))
    .or_else(|| {
      name.match_indices('.').find_map(|(dot, _)| {
        let extension = &name[dot + 1..];
        appearance.file_extensions.get(extension).or_else(|| base.file_extensions.get(extension))
      })
    })
    .or_else(|| {
      let language = language_id(path, &name);
      appearance.language_ids.get(language).or_else(|| base.language_ids.get(language))
    })
    .unwrap_or(&appearance.file);
  let icon = theme.icon_definitions.get(id)?;
  let glyph = char::from_u32(u32::from_str_radix(icon.font_character.strip_prefix('\\')?, 16).ok()?)?;
  Some((glyph.to_string().into(), icon.font_color))
}

/// Recognize special files and translate editor language names to the theme's language IDs.
fn language_id(path: &Path, name: &str) -> &'static str {
  match name {
    ".env" | ".flaskenv" | "user-dirs.dirs" => "dotenv",
    ".gitignore" => "ignore",
    "bun.lock" => "jsonc",
    "dockerfile" | "containerfile" => "dockerfile",
    "compose.yaml" | "compose.yml" | "docker-compose.yaml" | "docker-compose.yml" => "dockercompose",
    _ if name.starts_with(".env.") || name.ends_with(".env") => "dotenv",
    _ if name.starts_with("dockerfile.") || name.starts_with("containerfile.") => "dockerfile",
    _ if name.ends_with(".tsbuildinfo") => "json",
    _ if name.ends_with(".jsx") => "javascriptreact",
    _ => match crate::syntax::language_for(path) {
      "bash" => "shellscript",
      "tsx" => "typescriptreact",
      "cs" => "csharp",
      language => language,
    },
  }
}

/// Draw the Seti glyph in the shared file icon slot.
pub(crate) fn render(path: &Path, cx: &App) -> Div {
  let slot = h_flex().size_3().flex_none().justify_center().items_center();
  // Keep a Kit file glyph available when a path cannot be matched to the bundled theme.
  let Some((glyph, color)) = crate::file_icons::for_path(path, cx.theme().is_dark()) else {
    return slot.child(Icon::empty().path("icons/file-text.svg").size_3().text_color(cx.theme().muted_foreground));
  };
  // Scale down the padded Seti glyphs while keeping the file names aligned.
  slot.child(
    div()
      .font_family(crate::file_icons::FONT_FAMILY)
      .text_size(rems(1.375))
      .line_height(relative(1.))
      .text_color(color.unwrap_or(cx.theme().foreground))
      .child(glyph),
  )
}
