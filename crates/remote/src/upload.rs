//! Files a paired phone attaches to a message. They arrive in bounded pieces, each at a named offset, so that a lost connection is
//! resumed and a piece sent twice is written once. An upload waits in a folder of its own until a message claims it; one that is
//! cancelled or left behind is removed. The phone names the upload and suggests the file's name, never a path on this computer.
//!
//! Every function here blocks on the disk.

use crate::browse::confined;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
  fs,
  io::{self, Read as _, Write as _},
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard, PoisonError},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The largest file that is taken, in bytes.
pub const UPLOAD_LIMIT: u64 = 20 * 1024 * 1024;

/// The most bytes of one piece. In base64 it stays well below the longest line that is read.
pub const UPLOAD_CHUNK: usize = 128 * 1024;

/// The most uploads and project files one message can carry.
pub const ATTACHMENT_LIMIT: usize = 10;

/// The most uploads that wait for a message at once, which bounds the disk a phone can fill.
const PENDING_LIMIT: usize = 20;

/// How long an upload nobody touched is kept.
const STALE_AFTER: Duration = Duration::from_secs(60 * 60);

/// The longest name that is kept, in characters.
const NAME_LIMIT: usize = 80;

/// The bytes of an upload as far as they arrived.
const DATA: &str = "data";

/// What the phone said about the upload: its size and name.
const META: &str = "meta.json";

/// One change of the uploads at a time, since requests run beside each other.
static LOCK: Mutex<()> = Mutex::new(());

/// Takes the lock; a panic while holding it leaves nothing that could not be read again.
fn locked() -> MutexGuard<'static, ()> {
  LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The folder of one upload. The id becomes a folder name, so only letters, digits and `-` are taken.
fn slot(folder: &Path, upload: &str) -> Result<PathBuf, String> {
  let plain = !upload.is_empty() && upload.len() <= 64 && upload.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
  if plain {
    Ok(folder.join(upload))
  } else {
    Err("The upload is not understood.".to_string())
  }
}

/// The name a file is kept under: its last part, without what would end a mention of it or hide it.
fn safe_name(name: &str) -> String {
  let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
  let kept: String = name.chars().filter(|c| !c.is_control() && *c != '"').collect();
  let kept = kept.trim().trim_start_matches('.').trim();
  // A long name keeps its end, which holds the extension.
  let skip = kept.chars().count().saturating_sub(NAME_LIMIT);
  let kept: String = kept.chars().skip(skip).collect();
  if kept.is_empty() {
    "attachment".to_string()
  } else {
    kept
  }
}

/// The size and name an upload was begun with.
fn meta(slot: &Path) -> Option<(u64, String)> {
  let value: Value = serde_json::from_slice(&fs::read(slot.join(META)).ok()?).ok()?;
  Some((value["size"].as_u64()?, value["name"].as_str()?.to_string()))
}

/// How many bytes of an upload have arrived.
fn arrived(slot: &Path) -> u64 {
  fs::metadata(slot.join(DATA)).map_or(0, |data| data.len())
}

/// A sentence for a failure of the disk.
fn disk(error: io::Error) -> String {
  format!("The computer could not keep the file: {error}")
}

/// Removes the uploads that have not been written to for a while, except the one that is being asked about.
fn remove_stale(folder: &Path, keep: &Path) -> usize {
  let Ok(entries) = fs::read_dir(folder) else { return 0 };
  let mut left = 0;
  for slot in entries.filter_map(|entry| Some(entry.ok()?.path())).filter(|slot| slot != keep) {
    let written = fs::metadata(slot.join(DATA)).or_else(|_| fs::metadata(&slot)).and_then(|data| data.modified());
    if written.is_ok_and(|written| written.elapsed().is_ok_and(|age| age > STALE_AFTER)) {
      let _ = fs::remove_dir_all(&slot);
    } else {
      left += 1;
    }
  }
  left
}

/// Starts an upload, or says how far an earlier one of this id got.
pub fn begin_upload(folder: &Path, upload: &str, name: &str, size: u64) -> Result<Value, String> {
  if size == 0 {
    return Err("The file is empty.".to_string());
  }
  if size > UPLOAD_LIMIT {
    return Err(format!("The file is larger than {} MB.", UPLOAD_LIMIT / 1024 / 1024));
  }
  let slot = slot(folder, upload)?;
  let name = safe_name(name);
  let _lock = locked();
  let waiting = remove_stale(folder, &slot);
  // The same id with the same file goes on where it stopped; anything else under it starts over.
  if meta(&slot) != Some((size, name.clone())) {
    if waiting >= PENDING_LIMIT {
      return Err("Too many files are waiting. Send or remove some first.".to_string());
    }
    let _ = fs::remove_dir_all(&slot);
    fs::create_dir_all(&slot).map_err(disk)?;
    fs::write(slot.join(META), json!({ "size": size, "name": name }).to_string()).map_err(disk)?;
    fs::write(slot.join(DATA), []).map_err(disk)?;
  }
  Ok(json!({ "offset": arrived(&slot), "chunk": UPLOAD_CHUNK }))
}

/// Writes the piece that starts at `offset`. A piece that is there already is not written again. The last one checks what the
/// file is and drops one that cannot be attached.
pub fn append_upload(folder: &Path, upload: &str, offset: u64, data: &str) -> Result<Value, String> {
  let bytes = STANDARD.decode(data).map_err(|_| "The file did not arrive whole.".to_string())?;
  if bytes.len() > UPLOAD_CHUNK {
    return Err("The piece is too large.".to_string());
  }
  let slot = slot(folder, upload)?;
  let _lock = locked();
  let (size, _) = meta(&slot).ok_or("The upload is no longer there. Add the file again.")?;
  let have = arrived(&slot);
  let end = offset.saturating_add(bytes.len() as u64);
  if end <= have {
    return Ok(json!({ "offset": have }));
  }
  if offset != have || end > size {
    return Err("The file did not arrive in order.".to_string());
  }
  let mut file = fs::OpenOptions::new().append(true).open(slot.join(DATA)).map_err(disk)?;
  file.write_all(&bytes).map_err(disk)?;
  if end == size {
    if let Err(error) = kind(&slot.join(DATA)) {
      let _ = fs::remove_dir_all(&slot);
      return Err(error);
    }
  }
  Ok(json!({ "offset": end }))
}

/// The bytes of an upload that arrived whole, for a request that reads it without claiming it for a message.
pub(crate) fn upload_data(folder: &Path, upload: &str) -> Result<PathBuf, String> {
  let slot = slot(folder, upload)?;
  let _lock = locked();
  let (size, _) = meta(&slot).ok_or("The file is no longer on the computer. Pick it again.")?;
  if arrived(&slot) != size {
    return Err("The file has not arrived whole yet.".to_string());
  }
  Ok(slot.join(DATA))
}

/// Removes an upload. One that is gone already is fine.
pub fn cancel_upload(folder: &Path, upload: &str) -> Result<Value, String> {
  let slot = slot(folder, upload)?;
  let _lock = locked();
  match fs::remove_dir_all(slot) {
    Err(error) if error.kind() != io::ErrorKind::NotFound => Err(disk(error)),
    _ => Ok(json!({})),
  }
}

/// Removes every upload, which is done when the service starts: what was waiting belongs to connections that are gone.
pub fn clear_uploads(folder: &Path) {
  let _lock = locked();
  let _ = fs::remove_dir_all(folder);
}

/// What a file is, by its bytes: the extension a picture or PDF should have, or `None` for text, which keeps its name. Anything
/// else is refused, since an assistant cannot read it.
fn kind(file: &Path) -> Result<Option<&'static str>, String> {
  let mut start = [0; 12];
  let read = fs::File::open(file).and_then(|mut file| file.read(&mut start)).map_err(disk)?;
  let start = &start[..read];
  let picture = if start.starts_with(&[0xFF, 0xD8, 0xFF]) {
    Some("jpg")
  } else if start.starts_with(b"\x89PNG\r\n\x1a\n") {
    Some("png")
  } else if start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a") {
    Some("gif")
  } else if start.len() == 12 && start.starts_with(b"RIFF") && &start[8..] == b"WEBP" {
    Some("webp")
  } else if start.starts_with(b"%PDF-") {
    Some("pdf")
  } else {
    None
  };
  if picture.is_some() {
    return Ok(picture);
  }
  let bytes = fs::read(file).map_err(disk)?;
  if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
    return Err("Only pictures, PDF and text files can be attached.".to_string());
  }
  Ok(None)
}

/// The name with the extension that fits what the file is.
fn named(name: &str, extension: Option<&str>) -> String {
  let Some(extension) = extension else { return name.to_string() };
  let path = Path::new(name);
  let fits = path
    .extension()
    .and_then(|own| own.to_str())
    .is_some_and(|own| own.eq_ignore_ascii_case(extension) || (extension == "jpg" && own.eq_ignore_ascii_case("jpeg")));
  if fits {
    name.to_string()
  } else {
    format!("{}.{extension}", path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("attachment"))
  }
}

/// Uploads that were moved to where a message can name them, until it is known whether the message was taken.
#[derive(Debug, Default)]
pub struct Claimed {
  /// The files, in the order their uploads were named.
  pub files: Vec<PathBuf>,
  /// The folder of each, to which it goes back when the message is refused.
  slots: Vec<PathBuf>,
}

// Ending a claim one way or the other.
impl Claimed {
  /// The message was taken: the files stay.
  pub fn keep(self) {
    let _lock = locked();
    for slot in &self.slots {
      let _ = fs::remove_dir_all(slot);
    }
  }

  /// The message was not taken: the uploads wait again, so that the phone can retry without sending the bytes.
  pub fn undo(self) {
    let _lock = locked();
    for (file, slot) in self.files.iter().zip(&self.slots) {
      let _ = fs::rename(file, slot.join(DATA));
    }
  }
}

/// Moves finished uploads into `attachments`, under names that keep two of the same name apart. All or none.
pub fn claim_uploads(folder: &Path, uploads: &[String], attachments: &Path) -> Result<Claimed, String> {
  let mut found = Vec::new();
  let lock = locked();
  for upload in uploads {
    let slot = slot(folder, upload)?;
    if found.iter().any(|(other, _)| *other == slot) {
      continue;
    }
    let (size, name) = meta(&slot).ok_or("A file is no longer on the computer. Remove it and add it again.")?;
    if arrived(&slot) != size {
      return Err("A file has not arrived whole yet.".to_string());
    }
    let name = named(&name, kind(&slot.join(DATA))?);
    found.push((slot, name));
  }
  if !found.is_empty() {
    fs::create_dir_all(attachments).map_err(disk)?;
  }
  let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
  let mut claimed = Claimed::default();
  for (at, (slot, name)) in found.into_iter().enumerate() {
    // The time in front is also what the cleaning of attachments reads.
    let file = attachments.join(format!("{}-{name}", stamp + at as u128));
    if let Err(error) = fs::rename(slot.join(DATA), &file) {
      drop(lock);
      claimed.undo();
      return Err(disk(error));
    }
    claimed.files.push(file);
    claimed.slots.push(slot);
  }
  Ok(claimed)
}

/// The files of a project or conversation folder that a message names. Each has to be a file inside it, outside Git's own data.
pub fn referenced_files(root: &Path, references: &[String]) -> Result<Vec<PathBuf>, String> {
  references
    .iter()
    .map(|reference| {
      let there = confined(root, reference).is_ok_and(|target| target.is_file());
      // A quote would end the mention of the file in the message.
      if there && !reference.contains('"') && !reference.chars().any(char::is_control) {
        Ok(root.join(reference))
      } else {
        Err(format!("{reference} cannot be attached. It may have been moved."))
      }
    })
    .collect()
}
