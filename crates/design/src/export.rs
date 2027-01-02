//! Saving several boards and pictures of a design into one zip file.

use crate::{
  assets::{decode, Assets},
  render::Renderer,
};
use serde_json::Value;
use std::{
  collections::BTreeSet,
  fs::File,
  io::Write as _,
  path::Path,
  sync::atomic::{AtomicUsize, Ordering},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

/// Numbers the archives begun in this run, to keep their unfinished files apart.
static SAVES: AtomicUsize = AtomicUsize::new(0);

/// A file name made of a name from the design, which may hold anything, so that it cannot leave the folder it is
/// unpacked into.
fn plain(name: &str) -> String {
  let cleaned: String = name.chars().map(|letter| if matches!(letter, '/' | '\\' | ':') || letter.is_control() { '-' } else { letter }).collect();
  match cleaned.trim_start_matches('.') {
    "" => "picture".to_string(),
    cleaned => cleaned.to_string(),
  }
}

/// A name for `name` that no entry of the archive has yet, numbering it if needed, since a zip cannot hold two of one
/// name.
fn free(taken: &mut BTreeSet<String>, name: &str) -> String {
  let name = plain(name);
  let (stem, extension) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(stem, extension)| (stem, format!(".{extension}")));
  let mut candidate = name.clone();
  let mut number = 1;
  // Names that differ only in case would overwrite each other when unpacked on most Macs and on Windows.
  while !taken.insert(candidate.to_lowercase()) {
    number += 1;
    candidate = format!("{stem}-{number}{extension}");
  }
  candidate
}

/// Saves the `boards` as drawn, named after the design `stem` and their ids, and the pictures `images` as they were taken
/// in, into the zip file `to`. Gives the number of files in it; the first failure stops it and says which file it was.
pub fn save_zip(renderer: &Renderer, assets: &Assets, stem: &str, boards: &[Value], images: &[String], to: &Path) -> Result<usize, String> {
  // The archive is written beside the file and moved over, so that a failure cannot leave half of it. Each save writes a
  // file of its own, since a second one to the same place may start before the first is done.
  let partial = to.with_extension(format!("{}.zip.partial", SAVES.fetch_add(1, Ordering::Relaxed)));
  let written =
    write(renderer, assets, stem, boards, images, &partial).and_then(|()| std::fs::rename(&partial, to).map_err(|error| error.to_string()));
  if written.is_err() {
    // What was left unfinished is of no use; the failure that is reported is the first one.
    let _ = std::fs::remove_file(&partial);
  }
  written.map(|()| boards.len() + images.len())
}

/// Writes the archive of `save_zip` into `file`.
fn write(renderer: &Renderer, assets: &Assets, stem: &str, boards: &[Value], images: &[String], file: &Path) -> Result<(), String> {
  let mut archive = ZipWriter::new(File::create(file).map_err(|error| error.to_string())?);
  // Pictures are compressed already, so they are only stored.
  let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
  let mut taken = BTreeSet::new();
  let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
    archive.start_file(free(&mut taken, name), options).map_err(|error| format!("{name}: {error}"))?;
    archive.write_all(bytes).map_err(|error| format!("{name}: {error}"))
  };
  for board in boards {
    let name = format!("{stem}-{}.png", board["id"].as_str().unwrap_or("board"));
    let bytes = renderer.png(board).map_err(|error| format!("{name}: {error}"))?;
    add(&name, &bytes)?;
  }
  for name in images {
    let (_, bytes) = assets.get(name).and_then(|url| decode(url)).ok_or_else(|| format!("{name}: the picture is damaged."))?;
    add(name, &bytes)?;
  }
  archive.finish().map_err(|error| error.to_string())?;
  Ok(())
}
