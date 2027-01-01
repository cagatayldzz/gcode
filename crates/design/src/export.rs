//! Saving several boards and pictures of a design into one folder.

use crate::{
  assets::{decode, Assets},
  render::Renderer,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A file name made of a name from the design, which may hold anything, so that it cannot leave the folder it is put in.
fn plain(name: &str) -> String {
  let cleaned: String = name.chars().map(|letter| if matches!(letter, '/' | '\\' | ':') || letter.is_control() { '-' } else { letter }).collect();
  match cleaned.trim_start_matches('.') {
    "" => "picture".to_string(),
    cleaned => cleaned.to_string(),
  }
}

/// A path in `folder` for `name` where no file is yet, numbering the name if needed, so that nothing is overwritten.
fn free(folder: &Path, name: &str) -> PathBuf {
  let name = plain(name);
  let (stem, extension) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(stem, extension)| (stem, format!(".{extension}")));
  let mut path = folder.join(&name);
  let mut number = 1;
  while path.exists() {
    number += 1;
    path = folder.join(format!("{stem}-{number}{extension}"));
  }
  path
}

/// Saves the `boards` as drawn, named after the design `stem` and their ids, and the pictures `images` as they were taken
/// in. Gives the number of files written; the first failure stops it and says which file it was.
pub fn save_all(renderer: &Renderer, assets: &Assets, stem: &str, boards: &[Value], images: &[String], folder: &Path) -> Result<usize, String> {
  for board in boards {
    let name = format!("{stem}-{}.png", board["id"].as_str().unwrap_or("board"));
    renderer.export(board, &free(folder, &name)).map_err(|error| format!("{name}: {error}"))?;
  }
  for name in images {
    let (_, bytes) = assets.get(name).and_then(|url| decode(url)).ok_or_else(|| format!("{name}: the picture is damaged."))?;
    std::fs::write(free(folder, name), bytes).map_err(|error| format!("{name}: {error}"))?;
  }
  Ok(boards.len() + images.len())
}
