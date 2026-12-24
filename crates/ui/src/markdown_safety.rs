//! What a Markdown document is allowed to reach from its preview. A document can come from anywhere, so showing it must not
//! contact a server, open a program, or read files outside its own folder.

use gpui_kit::{App, Asset, ImageSource, ImgResourceLoader, Resource};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Documents larger than this are not formatted: the whole text is parsed again after every edit.
pub const PREVIEW_LIMIT: usize = 512 * 1024;

/// Whether a clicked link may be handed to the system: web and mail addresses only.
pub fn is_safe_link(url: &str) -> bool {
  let url = url.trim();
  ["https://", "http://", "mailto:"].iter().any(|scheme| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)))
}

/// The file an image of a document in `folder` names, if it is inside that folder. Remote addresses, absolute paths and paths
/// that climb out, directly or through a symbolic link, give `None`.
pub fn local_image(folder: &Path, uri: &str) -> Option<PathBuf> {
  if uri.contains(':') {
    return None;
  }
  let relative = Path::new(uri);
  if !relative.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
    return None;
  }
  let file = folder.join(relative).canonicalize().ok()?;
  file.starts_with(folder.canonicalize().ok()?).then_some(file)
}

/// Resolves an image of a document off the interface thread, since following its links reads the disk.
struct LocalImage;

impl Asset for LocalImage {
  /// The document's folder, the address it names, and how often its preview was opened, so that reopening looks again.
  type Source = (PathBuf, String, u64);
  type Output = Option<PathBuf>;

  /// Runs [`local_image`] as a background load.
  fn load(source: Self::Source, _: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
    // Taken apart before the future, which must not hold on to the application.
    let (folder, uri, _) = source;
    async move { local_image(&folder, &uri) }
  }
}

/// The image of a Markdown preview that `uri` names: nothing is drawn until it is known to lie inside `folder`.
pub(crate) fn image_source(folder: PathBuf, uri: String, opened: u64) -> ImageSource {
  let request = (folder, uri, opened);
  ImageSource::Custom(Arc::new(move |window, cx| {
    // An address that is not allowed gives the empty path, which fails to load like a missing image.
    let file = window.use_asset::<LocalImage>(&request, cx)?.unwrap_or_default();
    window.use_asset::<ImgResourceLoader>(&Resource::Path(file.into()), cx)
  }))
}
