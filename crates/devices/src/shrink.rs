//! A picture of a screen as a JPEG of a chosen size and quality, for a viewer at the other end of a network.

use super::Picture;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, ImageFormat};

impl Picture {
  /// The picture as a JPEG whose longer side is at most `longest` pixels, with the size of the screen it was taken of, which is
  /// what places of touches are counted in.
  pub fn jpeg(&self, longest: u32, quality: u8) -> Result<(Vec<u8>, (u32, u32)), String> {
    let failed = |error: image::ImageError| format!("Could not encode the picture of the screen: {error}");
    let picture = match self {
      Picture::Jpeg(bytes) => image::load_from_memory_with_format(bytes, ImageFormat::Jpeg).map_err(failed)?,
      Picture::Png(bytes) => image::load_from_memory_with_format(bytes, ImageFormat::Png).map_err(failed)?,
      Picture::Bgra { width, height, pixels, .. } => {
        let mut pixels = pixels.as_ref().clone();
        pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
        let buffer = image::RgbaImage::from_raw(*width, *height, pixels).ok_or("The device sent a picture that cannot be read.")?;
        DynamicImage::ImageRgba8(buffer)
      }
    };
    let size = (picture.width(), picture.height());
    let picture = if size.0.max(size.1) > longest { picture.resize(longest, longest, FilterType::Triangle) } else { picture };
    let mut bytes = Vec::new();
    // A JPEG has no transparency, which a screen does not need.
    JpegEncoder::new_with_quality(&mut bytes, quality).encode_image(&picture.to_rgb8()).map_err(failed)?;
    Ok((bytes, size))
  }
}
