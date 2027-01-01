//! The kinds of file that open as a preview, and the state of an image while it loads.

use super::*;
use crate::strings::tr;

/// The file types opened through a preview instead of the text editor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewFormat {
  /// A format decoded by the Kit from a bounded byte buffer.
  Raster(ImageFormat),
  Svg,
  Icns,
  Glb,
}

/// Decoded previews keep vector artwork available for viewport-sized rasterization.
pub(super) enum DecodedImage {
  Raster(Arc<RenderImage>),
  Svg(Arc<SvgDocument>),
}

impl PreviewFormat {
  /// Classify the preview format by extension without depending on letter case.
  pub(super) fn for_path(path: &Path) -> Option<Self> {
    let extension = path.extension()?.to_str()?;
    // Use the Kit image decoder for raster formats, sharing the existing preview size limit.
    match extension.to_ascii_lowercase().as_str() {
      "png" => Some(Self::Raster(ImageFormat::Png)),
      "jpg" | "jpeg" => Some(Self::Raster(ImageFormat::Jpeg)),
      "ico" => Some(Self::Raster(ImageFormat::Ico)),
      // The Kit decodes still and animated WebP, so these need no conversion of their own.
      "webp" => Some(Self::Raster(ImageFormat::Webp)),
      "svg" => Some(Self::Svg),
      "icns" => Some(Self::Icns),
      "glb" => Some(Self::Glb),
      _ => None,
    }
  }

  /// Convert a supported image into the render data consumed by the editor preview.
  pub(super) fn decode(self, path: &Path, source: Option<String>, renderer: SvgRenderer) -> Result<DecodedImage, String> {
    match self {
      Self::Raster(format) => {
        let mut bytes = Vec::new();
        fs::File::open(path).and_then(|file| file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
          return Err(tr("previewTypesImageToo").into());
        }
        Image::from_bytes(format, bytes).to_image_data(renderer).map(DecodedImage::Raster).map_err(|error| error.to_string())
      }
      Self::Svg => {
        let bytes = match source {
          Some(source) => source.into_bytes(),
          None => {
            let mut bytes = Vec::new();
            fs::File::open(path).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)).map_err(|error| error.to_string())?;
            bytes
          }
        };
        // Bound disk and unsaved source alike before handing them to the SVG parser.
        if bytes.len() as u64 > MAX_FILE_BYTES {
          return Err(tr("previewTypesSvgToo").into());
        }
        SvgDocument::parse(&bytes, &renderer).map(Arc::new).map(DecodedImage::Svg)
      }
      Self::Glb => Err(tr("previewTypesModelShown").into()),
      Self::Icns => {
        if !cfg!(target_os = "macos") {
          return Err(tr("previewTypesIconFiles").into());
        }
        let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
        let png = scratch.path().join("preview.png");
        let output = std::process::Command::new("/usr/bin/sips")
          .args(["-s", "format", "png", "-Z", "1024"])
          .arg(path)
          .arg("--out")
          .arg(&png)
          .output()
          .map_err(|error| error.to_string())?;
        if !output.status.success() {
          return Err(tr("previewTypesMacosDecodeFailed").into());
        }
        let bytes = fs::read(png).map_err(|error| error.to_string())?;
        Image::from_bytes(ImageFormat::Png, bytes).to_image_data(renderer).map(DecodedImage::Raster).map_err(|error| error.to_string())
      }
    }
  }
}

/// Tracks asynchronous loading, decoded render data, or a recoverable preview failure.
pub(super) enum ImagePreview {
  Loading {
    _task: Task<()>,
  },
  Ready(Arc<RenderImage>),
  Svg(Entity<SvgPreview>),
  Model(Entity<ModelViewer>),
  /// A binary file as hexadecimal rows.
  Hex(Entity<HexView>),
  Failed(SharedString),
}
