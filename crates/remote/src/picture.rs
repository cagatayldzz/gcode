//! A picture a paired phone sends with a message. Only a JPEG or PNG is taken, and it is written under a name this computer
//! chooses, so a phone never names a file of its own.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{
  io,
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
