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

/// Interprets a clicked assistant link as a local path, relative to the conversation when needed.
pub fn reply_file_path(folder: &Path, uri: &str) -> Option<PathBuf> {
  // A file URL may name this machine explicitly. Other authorities and network paths are never downloaded as local files.
  let uri = uri.trim();
  if uri.starts_with('#') {
    return None;
  }
  let file_url = uri.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"));
  let raw = if file_url {
    let location = uri[7..].split(['?', '#']).next()?;
    let location = location.strip_prefix("localhost").unwrap_or(location);
    if !location.starts_with('/') {
      return None;
    }
    location
  } else {
    uri
  };
  let decoded = percent_decoded(raw)?;
  // File URLs put a leading slash before a Windows drive letter. Only a drive prefix may contain a colon on Windows.
  let local = if cfg!(windows) && file_url { decoded.strip_prefix('/').unwrap_or(&decoded) } else { &decoded };
  let path = Path::new(local);
  let colon = if cfg!(windows) && path.is_absolute() { local.get(2..).unwrap_or(local) } else { local };
  if local.is_empty()
    || local.contains('\0')
    || local.starts_with("//")
    || local.starts_with('\\')
    || local.starts_with("/\\")
    || (cfg!(windows) && local.starts_with('/') && !path.is_absolute())
    || (file_url && !path.is_absolute())
    || ((!path.is_absolute() || cfg!(windows)) && colon.contains(':'))
  {
    return None;
  }
  path.file_name()?;
  Some(folder.join(path))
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

/// The largest picture a reply shows: it is read and decoded whole.
const REPLY_IMAGE_LIMIT: u64 = 20 * 1024 * 1024;

/// The file endings a reply may show as a picture. SVG is left out, since drawing one can read further files.
const REPLY_IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// The picture an assistant's reply names: a file of this computer, anywhere, since assistants save screenshots outside the
/// conversation's `folder`. Showing one sends nothing anywhere, while an address with a scheme (a server, `file:`, `data:`) or
/// a network path gives `None`, as does anything that is not a picture file of a size worth decoding.
pub fn reply_image(folder: &Path, uri: &str) -> Option<PathBuf> {
  // A Markdown address writes spaces and other characters as `%XX`.
  let decoded = percent_decoded(uri)?;
  if decoded.contains(':') || decoded.starts_with("//") || decoded.starts_with('\\') {
    return None;
  }
  // An absolute path replaces the folder. Links are followed, so that the ending and size checked are the real file's.
  let file = folder.join(decoded).canonicalize().ok()?;
  let extension = file.extension()?.to_str()?.to_ascii_lowercase();
  let details = file.metadata().ok()?;
  (REPLY_IMAGE_EXTENSIONS.contains(&extension.as_str()) && details.is_file() && details.len() <= REPLY_IMAGE_LIMIT).then_some(file)
}

/// `uri` with its `%XX` escapes read; a `%` that starts none is kept. `None` when the bytes are not text.
fn percent_decoded(uri: &str) -> Option<String> {
  let mut bytes = Vec::with_capacity(uri.len());
  let mut rest = uri.as_bytes();
  while let Some((&byte, tail)) = rest.split_first() {
    let escaped = (byte == b'%')
      .then(|| tail.get(..2))
      .flatten()
      .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
      .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
    bytes.push(escaped.unwrap_or(byte));
    rest = if escaped.is_some() { &tail[2..] } else { tail };
  }
  String::from_utf8(bytes).ok()
}

/// Resolves a picture of a reply off the interface thread, since looking at the file reads the disk.
struct ReplyImage;

impl Asset for ReplyImage {
  /// The conversation's folder and the address the reply names.
  type Source = (PathBuf, String);
  type Output = Option<PathBuf>;

  /// Runs [`reply_image`] as a background load.
  fn load(source: Self::Source, _: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
    let (folder, uri) = source;
    async move { reply_image(&folder, &uri) }
  }
}

/// The picture of a reply that `uri` names: nothing is drawn until it is known to be a picture file of this computer.
pub(crate) fn reply_image_source(folder: PathBuf, uri: String) -> ImageSource {
  let request = (folder, uri);
  ImageSource::Custom(Arc::new(move |window, cx| {
    // An address that is not allowed gives the empty path, which fails to load like a missing image.
    let file = window.use_asset::<ReplyImage>(&request, cx)?.unwrap_or_default();
    window.use_asset::<ImgResourceLoader>(&Resource::Path(file.into()), cx)
  }))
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
