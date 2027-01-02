//! Draws a board into pixels. Reading the fonts takes a moment, so one `Renderer` is made per design and kept; both it and
//! the drawing belong on a background thread.

use crate::{
  assets::{decode, Assets, FONTS, REFERENCE},
  svg::svg,
};
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::{
  collections::HashMap,
  path::{Path, PathBuf},
  sync::Arc,
};

/// The largest side a drawing may have, which keeps a mistaken size from taking all the memory.
const LIMIT: f64 = 8192.;

/// A drawn board: rows of red, green, blue and alpha, not multiplied by the alpha.
pub struct Picture {
  /// The width in pixels.
  pub width: u32,
  /// The height in pixels.
  pub height: u32,
  /// The pixels.
  pub rgba: Vec<u8>,
}

/// What drawing the boards of one design needs.
pub struct Renderer {
  fonts: Arc<usvg::fontdb::Database>,
  /// The folder the design is in, which pictures not yet taken into the file are named from.
  folder: PathBuf,
  /// The pictures of the design, by the name an image node gives them.
  pictures: Arc<HashMap<String, usvg::ImageKind>>,
}

impl Renderer {
  /// For the design at `file` with its `assets`: the system's fonts and those of the design.
  pub fn new(file: &Path, assets: &Assets) -> Self {
    let file = &crate::branches::main_of(file);
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut fonts = usvg::fontdb::Database::new();
    let mut own = folder.join(file.file_stem().unwrap_or_default());
    own.set_extension("assets");
    fonts.load_fonts_dir(own.join("fonts"));
    let mut pictures = HashMap::new();
    for (name, url) in assets {
      let Some((kind, data)) = decode(url) else { continue };
      if name.starts_with(FONTS) {
        fonts.load_font_data(data);
        continue;
      }
      let data = Arc::new(data);
      let picture = match kind {
        "image/png" => usvg::ImageKind::PNG(data),
        "image/jpeg" => usvg::ImageKind::JPEG(data),
        "image/gif" => usvg::ImageKind::GIF(data),
        "image/webp" => usvg::ImageKind::WEBP(data),
        _ => continue,
      };
      pictures.insert(format!("{REFERENCE}{name}"), picture);
    }
    fonts.load_system_fonts();
    Self { fonts: Arc::new(fonts), folder, pictures: Arc::new(pictures) }
  }

  /// Draws a board at `scale` times its size.
  pub fn draw(&self, board: &Value, scale: f64) -> Result<Picture, String> {
    let pictures = self.pictures.clone();
    let files = usvg::ImageHrefResolver::default_string_resolver();
    let options = usvg::Options {
      resources_dir: Some(self.folder.clone()),
      fontdb: self.fonts.clone(),
      // A name of an asset is looked up in the design; anything else is a file, as before.
      image_href_resolver: usvg::ImageHrefResolver {
        resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
        resolve_string: Box::new(move |href, options| pictures.get(href).cloned().or_else(|| files(href, options))),
      },
      ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg(board), &options).map_err(|error| error.to_string())?;
    let size = tree.size();
    let scale = scale.min(LIMIT / f64::from(size.width().max(size.height()))) as f32;
    let (width, height) = ((size.width() * scale).round().max(1.) as u32, (size.height() * scale).round().max(1.) as u32);
    let mut pixels = tiny_skia::Pixmap::new(width, height).ok_or("The board is too large to draw.")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
    let rgba = pixels.pixels().iter().flat_map(|pixel| {
      let color = pixel.demultiply();
      [color.red(), color.green(), color.blue(), color.alpha()]
    });
    Ok(Picture { width, height, rgba: rgba.collect() })
  }

  /// Saves a board at its own size as a PNG without transparency, which the stores refuse in a screenshot.
  pub fn export(&self, board: &Value, file: &Path) -> Result<(), String> {
    std::fs::write(file, self.png(board)?).map_err(|error| error.to_string())
  }

  /// The bytes of the PNG that `export` writes, for putting into an archive.
  pub fn png(&self, board: &Value) -> Result<Vec<u8>, String> {
    let picture = self.draw(board, 1.)?;
    // What is see-through lies on black.
    let rgb: Vec<u8> = picture
      .rgba
      .as_chunks::<4>()
      .0
      .iter()
      .flat_map(|pixel| {
        let over = |value: u8| (u16::from(value) * u16::from(pixel[3]) / 255) as u8;
        [over(pixel[0]), over(pixel[1]), over(pixel[2])]
      })
      .collect();
    let image = image::RgbImage::from_raw(picture.width, picture.height, rgb).ok_or("The picture could not be made.")?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok(bytes.into_inner())
  }
}
