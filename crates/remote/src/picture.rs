//! The pictures of messages. One a paired phone sends is taken only as a JPEG or PNG, and it is written under a name this
//! computer chooses, so a phone never names a file of its own. One a phone shows is read only from the folders it is given.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::ImageFormat;
use serde_json::{json, Value};
use std::{
  io::{self, Cursor},
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

/// The largest picture that is taken, in bytes.
pub const PICTURE_LIMIT: usize = 2 * 1024 * 1024;

/// Writes the picture given in base64 into `folder` and returns the file. Blocks on the disk.
pub fn save_picture(folder: &Path, image: &str) -> io::Result<PathBuf> {
  let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why);
  let bytes = STANDARD.decode(image).map_err(|_| invalid("The picture is not readable."))?;
  if bytes.len() > PICTURE_LIMIT {
    return Err(invalid("The picture is too large."));
  }
  // What the bytes are decides the extension, not what the phone says.
  let extension = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
    "jpg"
  } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
    "png"
  } else {
    return Err(invalid("The picture is neither a JPEG nor a PNG."));
  };
  std::fs::create_dir_all(folder)?;
  let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let file = folder.join(format!("{stamp}-phone.{extension}"));
  std::fs::write(&file, bytes)?;
  Ok(file)
}

/// The longer side, in pixels, of a picture as a phone is sent it: sharp on its screen without carrying a whole retina capture.
const SHOWN_SIDE: u32 = 2048;

/// The largest file that is read to be shown, in bytes.
const SHOWN_SOURCE_LIMIT: u64 = 20 * 1024 * 1024;

/// The picture at `path`, relative to `root` or absolute, as base64 under `image`. It has to lie in `root` or in `attachments`,
/// with links followed, and its bytes have to be a picture, so that a phone cannot read other files this way. Blocks on the disk.
pub fn read_picture(root: &Path, attachments: &Path, path: &str) -> Result<Value, String> {
  let unreadable = || "The picture cannot be read.".to_string();
  let file = root.join(path).canonicalize().map_err(|_| unreadable())?;
  let inside = [root, attachments].iter().any(|folder| folder.canonicalize().is_ok_and(|folder| file.starts_with(folder)));
  if !inside {
    return Err("The picture is outside the folders a phone may see.".to_string());
  }
  let size = std::fs::metadata(&file).map_err(|_| unreadable())?.len();
  if size > SHOWN_SOURCE_LIMIT {
    return Err("The picture is too large.".to_string());
  }
  let bytes = std::fs::read(&file).map_err(|_| unreadable())?;
  let shown = shrunk(&bytes).unwrap_or(bytes);
  // Formats this computer does not re-encode go as they are, while they are small enough for one answer.
  let picture = [b"\xFF\xD8\xFF".as_slice(), b"\x89PNG", b"GIF8", b"BM"].iter().any(|start| shown.starts_with(start))
    || (shown.starts_with(b"RIFF") && shown.get(8..12) == Some(b"WEBP".as_slice()));
  if !picture || shown.len() > PICTURE_LIMIT {
    return Err(unreadable());
  }
  Ok(json!({ "image": STANDARD.encode(shown) }))
}

/// A JPEG or PNG scaled to [`SHOWN_SIDE`] and encoded as JPEG; `None` for one that is already small and for other formats.
fn shrunk(bytes: &[u8]) -> Option<Vec<u8>> {
  let format = image::guess_format(bytes).ok()?;
  if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
    return None;
  }
  let decoded = image::load_from_memory_with_format(bytes, format).ok()?;
  let large = decoded.width().max(decoded.height()) > SHOWN_SIDE;
  if !large && bytes.len() <= PICTURE_LIMIT / 2 {
    return None;
  }
  let scaled = if large { decoded.thumbnail(SHOWN_SIDE, SHOWN_SIDE) } else { decoded };
  let mut encoded = Cursor::new(Vec::new());
  // JPEG has no transparency, so the alpha channel is dropped.
  scaled.to_rgb8().write_to(&mut encoded, ImageFormat::Jpeg).ok()?;
  Some(encoded.into_inner())
}
