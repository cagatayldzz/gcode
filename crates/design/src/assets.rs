//! Pictures and fonts are carried inside the design file, as data URLs under `assets`, so that the file alone is the whole
//! design. An image node names one as `asset:<name>`. A node that names a file instead, which is how an assistant adds a
//! picture, gets the file taken in.

use crate::Document;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::Value;
use std::{
  collections::{btree_map::Entry, BTreeMap},
  path::Path,
  sync::Arc,
};

/// The assets of a design: each data URL by its name.
pub type Assets = BTreeMap<String, String>;

/// What an image node writes before the name of an asset.
pub const REFERENCE: &str = "asset:";

/// What the names of the fonts among the assets start with.
pub const FONTS: &str = "fonts/";

/// Files larger than this stay outside, which keeps a mistaken path from filling the design.
const LARGEST: u64 = 32 * 1024 * 1024;

/// The kinds of files a design carries: extension and media type.
const KINDS: [(&str, &str); 7] = [
  ("png", "image/png"),
  ("jpg", "image/jpeg"),
  ("jpeg", "image/jpeg"),
  ("gif", "image/gif"),
  ("webp", "image/webp"),
  ("ttf", "font/ttf"),
  ("otf", "font/otf"),
];

/// Takes the assets out of a document as it was read.
pub(crate) fn take(value: &mut Value) -> Assets {
  let taken = value.as_object_mut().and_then(|object| object.remove("assets"));
  let Some(Value::Object(assets)) = taken else { return Assets::new() };
  assets
    .into_iter()
    .filter_map(|(name, data)| match data {
      Value::String(data) => Some((name, data)),
      _ => None,
    })
    .collect()
}

/// The media type and the bytes of a data URL.
pub fn decode(url: &str) -> Option<(&str, Vec<u8>)> {
  let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
  Some((kind, STANDARD.decode(data).ok()?))
}

/// A file as a data URL, when it is of a kind a design carries and not too large.
fn read(file: &Path) -> Option<String> {
  let extension = file.extension()?.to_str()?.to_ascii_lowercase();
  let (_, kind) = KINDS.iter().find(|(known, _)| *known == extension)?;
  let metadata = std::fs::metadata(file).ok()?;
  if !metadata.is_file() || metadata.len() > LARGEST {
    return None;
  }
  Some(format!("data:{kind};base64,{}", STANDARD.encode(std::fs::read(file).ok()?)))
}

/// Puts data among the assets under a name, or under a numbered one when the name holds something else, and gives the name.
pub(crate) fn add(assets: &mut Assets, wanted: &str, data: String) -> String {
  let (stem, extension) = wanted.rsplit_once('.').unwrap_or((wanted, ""));
  let mut name = wanted.to_string();
  let mut number = 1;
  while assets.get(&name).is_some_and(|kept| *kept != data) {
    number += 1;
    name = format!("{stem}-{number}.{extension}");
  }
  assets.insert(name.clone(), data);
  name
}

/// Takes in the pictures that a list of nodes names as files or writes out in place.
fn embed_nodes(nodes: &mut Value, folder: &Path, assets: &mut Assets) -> bool {
  let mut changed = false;
  for node in nodes.as_array_mut().into_iter().flatten() {
    if let Some(children) = node.get_mut("children") {
      changed |= embed_nodes(children, folder, assets);
    }
    if node["type"] != "image" {
      continue;
    }
    let Some(source) = node["src"].as_str().filter(|source| !source.starts_with(REFERENCE)) else { continue };
    let found = match source.starts_with("data:") {
      true => decode(source).and_then(|(kind, _)| {
        let (extension, _) = KINDS.iter().find(|(_, known)| *known == kind)?;
        Some((format!("image.{extension}"), source.to_string()))
      }),
      false => read(&folder.join(source)).zip(Path::new(source).file_name()).map(|(data, name)| (name.to_string_lossy().into_owned(), data)),
    };
    // A picture that cannot be read keeps its path, and is taken in once the file is there.
    let Some((wanted, data)) = found else { continue };
    let name = add(assets, &wanted, data);
    node["src"] = Value::String(format!("{REFERENCE}{name}"));
    changed = true;
  }
  changed
}

// The assets of a document.
impl Document {
  /// Takes into the design at `file` every picture its nodes name as a file, and the fonts kept beside it. Says whether
  /// the document changed and has to be written.
  pub fn embed(&mut self, file: &Path) -> bool {
    let file = &crate::branches::main_of(file);
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut assets = self.assets.as_ref().clone();
    let mut changed = false;
    for board in self.value["boards"].as_array_mut().into_iter().flatten() {
      if let Some(nodes) = board.get_mut("nodes") {
        changed |= embed_nodes(nodes, &folder, &mut assets);
      }
    }
    let fonts = folder.join(file.file_stem().unwrap_or_default()).with_extension("assets").join("fonts");
    for font in std::fs::read_dir(fonts).into_iter().flatten().flatten().map(|entry| entry.path()) {
      let Some(name) = font.file_name().map(|name| format!("{FONTS}{}", name.to_string_lossy())) else { continue };
      if let Entry::Vacant(place) = assets.entry(name) {
        if let Some(data) = read(&font) {
          place.insert(data);
          changed = true;
        }
      }
    }
    if changed {
      self.assets = Arc::new(assets);
    }
    changed
  }

  /// Adds the assets of an earlier state that this one lacks, so that nothing it drew is lost. Says whether a node of
  /// this document names one of them.
  pub fn keep_assets(&mut self, earlier: &Assets) -> bool {
    let missing: Vec<(&String, &String)> = earlier.iter().filter(|(name, _)| !self.assets.contains_key(*name)).collect();
    if missing.is_empty() {
      return false;
    }
    let boards = self.value["boards"].to_string();
    let named = missing.iter().any(|(name, _)| boards.contains(&format!("\"{REFERENCE}{name}\"")));
    Arc::make_mut(&mut self.assets).extend(missing.into_iter().map(|(name, data)| (name.clone(), data.clone())));
    named
  }

  /// The names of the pictures the design carries.
  pub fn images(&self) -> Vec<String> {
    self.assets.keys().filter(|name| !name.starts_with(FONTS)).cloned().collect()
  }
}
