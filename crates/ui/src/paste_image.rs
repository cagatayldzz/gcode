//! Attaching a picture from the clipboard to a message: what is on it, and the copy in the data directory the message names.

use crate::strings::{tr, trf};
use gpui_kit::{App, ClipboardEntry, ClipboardItem, ImageFormat, Task};
use std::path::{Path, PathBuf};

/// The largest picture that is attached.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// What a paste holds that becomes an attachment instead of text.
pub(crate) enum Pasted {
  /// Picture files copied in the file manager.
  Files(Vec<PathBuf>),
  /// The picture itself, as copied in a browser or by a screenshot.
  Image(ImageFormat, Vec<u8>),
}

/// The pictures of a paste. `None` when it holds text or other files only, which the field pastes as usual.
pub(crate) fn pictures(clipboard: &ClipboardItem) -> Option<Pasted> {
  let files: Vec<PathBuf> = clipboard
    .entries()
    .iter()
    .filter_map(|entry| match entry {
      ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
      _ => None,
    })
    .flatten()
    .collect();
  if !files.is_empty() {
    let all_pictures = files.iter().all(|path| crate::attachment_marks::Kind::of(path) == crate::attachment_marks::Kind::Image);
    return all_pictures.then_some(Pasted::Files(files));
  }
  let image = clipboard.entries().iter().find_map(|entry| match entry {
    ClipboardEntry::Image(image) => Some((image.format, image.bytes.clone())),
    _ => None,
  });
  image.or_else(|| picture_beside_text(&clipboard.text()?)).map(|(format, bytes)| Pasted::Image(format, bytes))
}

/// A picture copied in a browser comes with its address as text, and the framework then reports the text only.
#[cfg(target_os = "macos")]
fn picture_beside_text(text: &str) -> Option<(ImageFormat, Vec<u8>)> {
  let pasteboard = objc2_app_kit::NSPasteboard::generalPasteboard();
  // Only for the paste that is being handled: the system's clipboard may hold something else by now, as it does in a test.
  if pasteboard.stringForType(&objc2_foundation::NSString::from_str("public.utf8-plain-text"))?.to_string() != text {
    return None;
  }
  [("public.png", ImageFormat::Png), ("public.jpeg", ImageFormat::Jpeg), ("public.tiff", ImageFormat::Tiff)]
    .into_iter()
    .find_map(|(kind, format)| Some((format, pasteboard.dataForType(&objc2_foundation::NSString::from_str(kind))?.to_vec())))
}

/// Elsewhere the framework's answer is all there is.
#[cfg(not(target_os = "macos"))]
fn picture_beside_text(_: &str) -> Option<(ImageFormat, Vec<u8>)> {
  None
}

/// Writes the pasted pictures into the data directory, off the interface thread, and returns the files to attach.
pub(crate) fn keep(pasted: Pasted, cx: &App) -> Task<Result<Vec<PathBuf>, String>> {
  let folder = ws_storage::data_dir().join("attachments");
  cx.background_executor().spawn(async move {
    match pasted {
      Pasted::Files(files) => files.iter().map(|file| keep_file(file, &folder)).collect(),
      Pasted::Image(format, bytes) => keep_bytes(format, bytes, &folder).map(|path| vec![path]),
    }
  })
}

/// A copy of a picture file, so that the message does not depend on a file that may be temporary.
fn keep_file(file: &Path, folder: &Path) -> Result<PathBuf, String> {
  let size = std::fs::metadata(file).map_err(|error| trf("Could not read the pasted image: {error}", &[&error]))?.len();
  if size > MAX_BYTES {
    return Err(tr("The pasted image is larger than 16 MB.").into());
  }
  crate::mentions::keep_copy(file, folder).map_err(|error| trf("Could not keep the pasted image: {error}", &[&error]))
}

/// Writes a picture from the clipboard, as PNG when its own format is one an assistant does not read.
fn keep_bytes(format: ImageFormat, bytes: Vec<u8>, folder: &Path) -> Result<PathBuf, String> {
  if bytes.len() as u64 > MAX_BYTES * 4 {
    return Err(tr("The pasted image is larger than 16 MB.").into());
  }
  let unreadable = |error: image::ImageError| trf("Could not read the pasted image: {error}", &[&error]);
  let (extension, bytes) = match format {
    ImageFormat::Png => ("png", bytes),
    ImageFormat::Jpeg => ("jpg", bytes),
    ImageFormat::Gif => ("gif", bytes),
    ImageFormat::Webp => ("webp", bytes),
    // A screenshot on the clipboard may be an uncompressed TIFF, far larger than the same picture as PNG.
    ImageFormat::Tiff | ImageFormat::Bmp => {
      let mut png = std::io::Cursor::new(Vec::new());
      image::load_from_memory(&bytes).map_err(unreadable)?.write_to(&mut png, image::ImageFormat::Png).map_err(unreadable)?;
      ("png", png.into_inner())
    }
    _ => return Err(tr("The pasted image is in a format that cannot be attached.").into()),
  };
  if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
    return Err(tr("The pasted image is empty or larger than 16 MB.").into());
  }
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
  let path = folder.join(format!("{stamp}-pasted.{extension}"));
  std::fs::create_dir_all(folder)
    .and_then(|()| ws_storage::write_private(&path, &bytes))
    .map_err(|error| trf("Could not keep the pasted image: {error}", &[&error]))?;
  Ok(path)
}
