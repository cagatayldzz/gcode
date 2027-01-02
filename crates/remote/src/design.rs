//! The designs of a project as a phone looks at them: their boards by name, and one board drawn as a picture.

use crate::DesignAction;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder as _};
use serde_json::{json, Value};
use std::path::Path;
use ws_design::{render::Renderer, Document};

/// The longest side of a picture sent to a phone.
const SIDE: f64 = 1600.;

/// Lists the designs of the project at `root`, or draws a board of one.
pub fn design(root: &Path, action: &DesignAction) -> Result<Value, String> {
  let files = ws_design::designs(root);
  let name = |file: &Path| file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
  match action {
    DesignAction::List => {
      let designs: Vec<Value> = files
        .iter()
        .filter_map(|file| {
          let document = Document::load(file).ok()?;
          let boards: Vec<Value> =
            document.boards().iter().filter_map(|board| Some(json!({ "id": board["id"].as_str()?, "name": board["name"].as_str() }))).collect();
          Some(json!({ "file": name(file), "boards": boards }))
        })
        .collect();
      Ok(json!({ "designs": designs }))
    }
    DesignAction::Board { file, board } => {
      // Only a design that the list showed is read.
      let path = files.iter().find(|path| name(path) == *file).ok_or("This design is no longer there.")?;
      let document = Document::load(path)?;
      let board = document.board(board).ok_or("This board is no longer there.")?;
      let longest = ws_design::frame(board);
      let scale = (SIDE / longest.w.max(longest.h).max(1.)).min(2.);
      let picture = Renderer::new(path, &document.assets).draw(board, scale)?;
      let mut png = Vec::new();
      PngEncoder::new(&mut png)
        .write_image(&picture.rgba, picture.width, picture.height, ExtendedColorType::Rgba8)
        .map_err(|error| error.to_string())?;
      Ok(json!({ "picture": STANDARD.encode(png) }))
    }
  }
}
