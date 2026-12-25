//! Embeds file-type SVGs alongside the GPUI Kit icon catalog.

use gpui_kit::{AssetSource, Result, SharedString};
use gpui_kit_assets::AllAssets;
use std::borrow::Cow;

/// The virtual path of the app's own icon, shown on the welcome screen.
pub const APP_ICON: &str = "app/icon.png";

/// The same picture the app bundle is built with, so the welcome screen and the Dock never drift apart.
const APP_ICON_PNG: &[u8] = include_bytes!("../../../apps/gcode-desktop/resources/icon.png");

/// The desktop asset source shared by all windows.
pub struct Assets;

/// The app's own icons: the marks of a conversation's status, the buttons of its summary and changes, and the logos of the assistants.
const STATUS_SVGS: &[(&str, &[u8])] = &[
  ("status/draft.svg", include_bytes!("../assets/status/draft.svg")),
  ("status/in-progress.svg", include_bytes!("../assets/status/in-progress.svg")),
  ("status/in-review.svg", include_bytes!("../assets/status/in-review.svg")),
  ("status/changed.svg", include_bytes!("../assets/status/changed.svg")),
  ("status/pull-request.svg", include_bytes!("../assets/status/pull-request.svg")),
  ("status/done.svg", include_bytes!("../assets/status/done.svg")),
  ("assistants/claude.svg", include_bytes!("../assets/assistants/claude.svg")),
  ("panel/summary.svg", include_bytes!("../assets/panel/summary.svg")),
  ("panel/changes.svg", include_bytes!("../assets/panel/changes.svg")),
];

/// Sorted virtual paths and SVG bytes, used for lookup and asset enumeration.
const FILE_SVGS: &[(&str, &[u8])] = &[
  ("file-icons/astro.svg", include_bytes!("../assets/seti/svg/astro.svg")),
  ("file-icons/c.svg", include_bytes!("../assets/seti/svg/c.svg")),
  ("file-icons/cjs.svg", include_bytes!("../assets/seti/svg/cjs.svg")),
  ("file-icons/cpp.svg", include_bytes!("../assets/seti/svg/cpp.svg")),
  ("file-icons/cs.svg", include_bytes!("../assets/seti/svg/cs.svg")),
  ("file-icons/css.svg", include_bytes!("../assets/seti/svg/css.svg")),
  ("file-icons/csv.svg", include_bytes!("../assets/seti/svg/csv.svg")),
  ("file-icons/dart.svg", include_bytes!("../assets/seti/svg/dart.svg")),
  ("file-icons/dockerfile.svg", include_bytes!("../assets/seti/svg/dockerfile.svg")),
  ("file-icons/gif.svg", include_bytes!("../assets/seti/svg/gif.svg")),
  ("file-icons/gitignore.svg", include_bytes!("../assets/seti/svg/gitignore.svg")),
  ("file-icons/go.svg", include_bytes!("../assets/seti/svg/go.svg")),
  ("file-icons/h.svg", include_bytes!("../assets/seti/svg/h.svg")),
  ("file-icons/hpp.svg", include_bytes!("../assets/seti/svg/hpp.svg")),
  ("file-icons/html.svg", include_bytes!("../assets/seti/svg/html.svg")),
  ("file-icons/ipynb.svg", include_bytes!("../assets/seti/svg/ipynb.svg")),
  ("file-icons/java.svg", include_bytes!("../assets/seti/svg/java.svg")),
  ("file-icons/jpg.svg", include_bytes!("../assets/seti/svg/jpg.svg")),
  ("file-icons/js.svg", include_bytes!("../assets/seti/svg/js.svg")),
  ("file-icons/json.svg", include_bytes!("../assets/seti/svg/json.svg")),
  ("file-icons/jsonc.svg", include_bytes!("../assets/seti/svg/jsonc.svg")),
  ("file-icons/jsx.svg", include_bytes!("../assets/seti/svg/jsx.svg")),
  ("file-icons/kt.svg", include_bytes!("../assets/seti/svg/kt.svg")),
  ("file-icons/less.svg", include_bytes!("../assets/seti/svg/less.svg")),
  ("file-icons/lua.svg", include_bytes!("../assets/seti/svg/lua.svg")),
  ("file-icons/makefile.svg", include_bytes!("../assets/seti/svg/makefile.svg")),
  ("file-icons/md.svg", include_bytes!("../assets/seti/svg/md.svg")),
  ("file-icons/mdx.svg", include_bytes!("../assets/seti/svg/mdx.svg")),
  ("file-icons/mjs.svg", include_bytes!("../assets/seti/svg/mjs.svg")),
  ("file-icons/package.svg", include_bytes!("../assets/seti/svg/package.svg")),
  ("file-icons/pdf.svg", include_bytes!("../assets/seti/svg/pdf.svg")),
  ("file-icons/php.svg", include_bytes!("../assets/seti/svg/php.svg")),
  ("file-icons/png.svg", include_bytes!("../assets/seti/svg/png.svg")),
  ("file-icons/ps1.svg", include_bytes!("../assets/seti/svg/ps1.svg")),
  ("file-icons/py.svg", include_bytes!("../assets/seti/svg/py.svg")),
  ("file-icons/r.svg", include_bytes!("../assets/seti/svg/r.svg")),
  ("file-icons/rb.svg", include_bytes!("../assets/seti/svg/rb.svg")),
  ("file-icons/rs.svg", include_bytes!("../assets/seti/svg/rs.svg")),
  ("file-icons/sass.svg", include_bytes!("../assets/seti/svg/sass.svg")),
  ("file-icons/scala.svg", include_bytes!("../assets/seti/svg/scala.svg")),
  ("file-icons/scss.svg", include_bytes!("../assets/seti/svg/scss.svg")),
  ("file-icons/sh.svg", include_bytes!("../assets/seti/svg/sh.svg")),
  ("file-icons/sql.svg", include_bytes!("../assets/seti/svg/sql.svg")),
  ("file-icons/svelte.svg", include_bytes!("../assets/seti/svg/svelte.svg")),
  ("file-icons/svg.svg", include_bytes!("../assets/seti/svg/svg.svg")),
  ("file-icons/swift.svg", include_bytes!("../assets/seti/svg/swift.svg")),
  ("file-icons/toml.svg", include_bytes!("../assets/seti/svg/toml.svg")),
  ("file-icons/ts.svg", include_bytes!("../assets/seti/svg/ts.svg")),
  ("file-icons/tsx.svg", include_bytes!("../assets/seti/svg/tsx.svg")),
  ("file-icons/txt.svg", include_bytes!("../assets/seti/svg/txt.svg")),
  ("file-icons/vue.svg", include_bytes!("../assets/seti/svg/vue.svg")),
  ("file-icons/xml.svg", include_bytes!("../assets/seti/svg/xml.svg")),
  ("file-icons/yaml.svg", include_bytes!("../assets/seti/svg/yaml.svg")),
  ("file-icons/yml.svg", include_bytes!("../assets/seti/svg/yml.svg")),
];

/// Return the virtual SVG path for a supported file extension or special file key.
pub(super) fn file_icon_path(key: &str) -> Option<&'static str> {
  let index = FILE_SVGS.binary_search_by_key(&key, |&(path, _)| path.trim_start_matches("file-icons/").trim_end_matches(".svg")).ok()?;
  Some(FILE_SVGS[index].0)
}

// Compose the project's file icons with the existing Kit component assets.
impl AssetSource for Assets {
  /// Resolve embedded SVG paths without allocating or copying their contents.
  fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
    // Keep missing file icons separate from Kit catalog lookups.
    if path.starts_with("file-icons/") {
      return Ok(FILE_SVGS.binary_search_by_key(&path, |&(name, _)| name).ok().map(|index| Cow::Borrowed(FILE_SVGS[index].1)));
    }
    if let Some(&(_, bytes)) = STATUS_SVGS.iter().find(|&&(name, _)| name == path) {
      return Ok(Some(Cow::Borrowed(bytes)));
    }
    // The app icon is not part of the Kit catalog either.
    if path == APP_ICON {
      return Ok(Some(Cow::Borrowed(APP_ICON_PNG)));
    }
    AllAssets.load(path)
  }

  /// Enumerate both icon sources under the requested asset prefix.
  fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
    let mut paths = AllAssets.list(prefix)?;
    paths.extend(FILE_SVGS.iter().filter(|(path, _)| path.starts_with(prefix)).map(|&(path, _)| path.into()));
    paths.extend(STATUS_SVGS.iter().filter(|(path, _)| path.starts_with(prefix)).map(|&(path, _)| path.into()));
    Ok(paths)
  }
}
