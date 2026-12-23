//! Resolves file-type SVGs and their light and dark palette colors.

use gpui_kit::{
  component::{h_flex, ActiveTheme as _, Icon},
  rems, App, Div, Hsla, ParentElement as _, Rems, Styled as _,
};
use serde::Deserialize;
use std::{collections::HashMap, path::Path, sync::LazyLock};

/// Resolve the bundled theme once, independently of which files are displayed.
static THEME: LazyLock<Option<IconTheme>> = LazyLock::new(|| {
  serde_json::from_str(include_str!("../assets/seti/icon-theme.json"))
    .map_err(|error| ws_activity::error("ui", || format!("Could not load file icons: {error}")))
    .ok()
});

/// The color keyed by an icon definition in the bundled theme.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconDefinition {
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

/// The base color associations and the light appearance overrides.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconTheme {
  icon_definitions: HashMap<String, IconDefinition>,
  #[serde(flatten)]
  dark: Associations,
  light: Associations,
}

/// Resolve the palette color using Seti's exact names, compound extensions and language associations.
fn color_for(path: &Path, name: &str, dark: bool) -> Option<Hsla> {
  let theme = THEME.as_ref()?;
  let base = &theme.dark;
  let appearance = if dark { base } else { &theme.light };
  let id = appearance
    .file_names
    .get(name)
    .or_else(|| base.file_names.get(name))
    .or_else(|| {
      name.match_indices('.').find_map(|(dot, _)| {
        let extension = &name[dot + 1..];
        appearance.file_extensions.get(extension).or_else(|| base.file_extensions.get(extension))
      })
    })
    .or_else(|| {
      let language = language_id(path, name);
      appearance.language_ids.get(language).or_else(|| base.language_ids.get(language))
    })
    .unwrap_or(&appearance.file);
  theme.icon_definitions.get(id)?.font_color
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
    _ if name.ends_with(".scss") => "scss",
    _ if name.ends_with(".dart") => "dart",
    _ if name.ends_with(".lua") => "lua",
    _ if name.ends_with(".ps1") => "powershell",
    _ if name.ends_with(".sql") => "sql",
    _ => match crate::syntax::language_for(path) {
      "bash" => "shellscript",
      "tsx" => "typescriptreact",
      "cs" => "csharp",
      language => language,
    },
  }
}

/// Choose a bundled SVG for a file name, sharing artwork with equivalent extensions.
fn svg_for(name: &str) -> Option<&'static str> {
  // Named project files come before extensions so a package manifest keeps its package icon.
  let key = match name {
    "package.json" | "package-lock.json" => "package",
    "cargo.lock" => "rs",
    ".gitignore" | ".gitattributes" | ".gitmodules" => "gitignore",
    "dockerfile" | "containerfile" | ".dockerignore" => "dockerfile",
    "makefile" | "gnumakefile" => "makefile",
    ".env" | ".editorconfig" => "toml",
    _ if name.starts_with(".env.") => "toml",
    _ if name.starts_with("dockerfile.") || name.starts_with("containerfile.") => "dockerfile",
    _ => match Path::new(name).extension()?.to_str()? {
      "bash" | "zsh" | "fish" => "sh",
      "cc" | "cxx" | "c++" => "cpp",
      "hh" | "hxx" => "hpp",
      "htm" | "xhtml" => "html",
      "ini" | "cfg" | "conf" => "toml",
      "jpeg" => "jpg",
      "bmp" | "ico" | "webp" => "png",
      "json5" | "lock" => "json",
      "markdown" => "md",
      "mts" | "cts" => "ts",
      "kts" => "kt",
      "pyi" => "py",
      "plist" => "xml",
      extension => extension,
    },
  };
  crate::assets::file_icon_path(key)
}

/// Draw the SVG in the shared file slot used by the Explorer, breadcrumb, and editor tabs.
pub(crate) fn render(path: &Path, cx: &App) -> Div {
  sized(path, rems(1.), cx)
}

/// The same icon in a slot of another size, such as the middle of an attachment tile.
pub(crate) fn sized(path: &Path, size: Rems, cx: &App) -> Div {
  let theme = cx.theme();
  let slot = h_flex().size(size).flex_none().justify_center().items_center();
  let name = path.file_name().and_then(|name| name.to_str()).map(str::to_ascii_lowercase);
  let svg = name.as_deref().and_then(svg_for);
  let Some(svg) = svg else {
    // The plain page is drawn a little smaller than the file-type marks, which have room around them.
    return slot.child(Icon::empty().path("icons/file-text.svg").size(size * 0.75).text_color(theme.muted_foreground));
  };
  // SVG masks receive the same appearance-aware colors in every file list.
  let color = if svg == "file-icons/astro.svg" {
    theme.warning
  } else {
    name.as_deref().and_then(|name| color_for(path, name, theme.is_dark())).unwrap_or(theme.muted_foreground)
  };
  slot.child(Icon::empty().path(svg).size(size).text_color(color))
}
