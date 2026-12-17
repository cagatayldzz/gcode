//! Visual baselines: a screenshot kept in the repository for each reference platform, and the comparison of a new one with it.
//!
//! A baseline is per platform because text and shadows are drawn differently by each system. A difference within the tolerance
//! (anti-aliasing, a one-step change of a color channel) still matches; anything else is reported with the number of pixels that
//! changed and an image that shows where.

use image::{DynamicImage, GenericImageView as _, Rgba, RgbaImage};
use std::{
  fmt, fs, io,
  path::{Path, PathBuf},
};

/// How much two screenshots may differ and still count as the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
  /// The largest difference of a single color channel that is ignored (0 to 255).
  pub channel: u8,
  /// The share of pixels (0 to 1) that may differ beyond that.
  pub ratio: f64,
}

impl Default for Tolerance {
  /// Anti-aliasing noise is ignored; a changed control is not.
  fn default() -> Self {
    Self { channel: 2, ratio: 0.001 }
  }
}

/// What differs between two screenshots of the same size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Difference {
  /// Pixels that differ by more than the channel tolerance.
  pub pixels: u64,
  /// The same as a share of all pixels.
  pub ratio: f64,
  /// The largest difference of any channel anywhere.
  pub largest: u8,
}

/// Why a screenshot does not match its baseline.
#[derive(Clone, Debug, PartialEq)]
pub enum Mismatch {
  /// The sizes differ, so no pixel can be compared.
  Size { baseline: (u32, u32), actual: (u32, u32) },
  /// The sizes are the same and too many pixels differ.
  Pixels(Difference),
}

// Said the way a failing check prints it.
impl fmt::Display for Mismatch {
  /// A sentence with the numbers to look at.
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Size { baseline, actual } => {
        write!(formatter, "the screenshot is {}x{} pixels, the baseline {}x{}", actual.0, actual.1, baseline.0, baseline.1)
      }
      Self::Pixels(difference) => write!(
        formatter,
        "{} pixels differ ({:.3}% of the image, largest channel difference {})",
        difference.pixels,
        difference.ratio * 100.,
        difference.largest
      ),
    }
  }
}

/// The largest difference of one channel between two pixels.
fn delta(left: Rgba<u8>, right: Rgba<u8>) -> u8 {
  left.0.iter().zip(right.0).map(|(left, right)| left.abs_diff(right)).max().unwrap_or(0)
}

/// Compares two screenshots. `Ok` carries what differed within the tolerance, so a check can print how close it was.
pub fn compare(baseline: &DynamicImage, actual: &DynamicImage, tolerance: Tolerance) -> Result<Difference, Mismatch> {
  if baseline.dimensions() != actual.dimensions() {
    return Err(Mismatch::Size { baseline: baseline.dimensions(), actual: actual.dimensions() });
  }
  let (mut pixels, mut largest) = (0u64, 0u8);
  for (x, y, expected) in baseline.pixels() {
    let found = delta(expected, actual.get_pixel(x, y));
    largest = largest.max(found);
    pixels += u64::from(found > tolerance.channel);
  }
  let total = u64::from(baseline.width()) * u64::from(baseline.height());
  let difference = Difference { pixels, ratio: if total == 0 { 0. } else { pixels as f64 / total as f64 }, largest };
  if difference.ratio > tolerance.ratio {
    return Err(Mismatch::Pixels(difference));
  }
  Ok(difference)
}

/// An image of the same size that shows the pixels beyond the tolerance in red over a dimmed copy of the screenshot.
pub fn difference_image(baseline: &DynamicImage, actual: &DynamicImage, tolerance: Tolerance) -> RgbaImage {
  let (width, height) = actual.dimensions();
  let mut image = RgbaImage::new(width, height);
  for (x, y, found) in actual.pixels() {
    let differs = x < baseline.width() && y < baseline.height() && delta(baseline.get_pixel(x, y), found) > tolerance.channel;
    let dim = |channel: u8| channel / 3;
    image.put_pixel(x, y, if differs { Rgba([255, 0, 0, 255]) } else { Rgba([dim(found[0]), dim(found[1]), dim(found[2]), 255]) });
  }
  image
}

/// The platform whose baselines apply: the operating system the check runs on.
pub fn platform() -> &'static str {
  std::env::consts::OS
}

/// Where the baseline `name` of `platform` is kept under `directory`.
pub fn baseline_path(directory: &Path, platform: &str, name: &str) -> PathBuf {
  directory.join(platform).join(format!("{name}.png"))
}

/// A name that is safe as a file name: no path parts, no hidden files.
fn valid_name(name: &str) -> bool {
  !name.is_empty()
    && name.len() <= 100
    && !name.starts_with('.')
    && name.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
}

/// How a check of one screenshot ended.
#[derive(Debug, PartialEq)]
pub enum Verdict {
  /// The screenshot matches the baseline.
  Matched(Difference),
  /// There was no baseline and one was written, because the caller asked for baselines to be updated.
  Created(PathBuf),
  /// The baseline was replaced by the screenshot, because the caller asked for baselines to be updated.
  Updated(PathBuf),
  /// There is no baseline for this platform. The check fails: a screenshot with nothing to compare to proves nothing.
  Missing(PathBuf),
  /// The screenshot differs. The screenshot and the difference image were written next to each other in `failures`.
  Different { mismatch: Mismatch, actual: PathBuf, difference: Option<PathBuf> },
}

impl Verdict {
  /// Whether the check passed.
  pub fn passed(&self) -> bool {
    matches!(self, Self::Matched(_) | Self::Created(_) | Self::Updated(_))
  }
}

/// Checks `actual` against the baseline `name` of this platform in `baselines`. With `update` a missing or different baseline is
/// written instead of failing; without it a failure leaves the screenshot and an image of the difference in `failures`.
pub fn check(baselines: &Path, failures: &Path, name: &str, actual: &DynamicImage, tolerance: Tolerance, update: bool) -> io::Result<Verdict> {
  if !valid_name(name) {
    return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("\"{name}\" is not a name for a baseline")));
  }
  let path = baseline_path(baselines, platform(), name);
  let existed = path.is_file();
  let write = |path: &Path| -> io::Result<()> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)?;
    }
    actual.save(path).map_err(io::Error::other)
  };
  if !existed {
    if update {
      write(&path)?;
      return Ok(Verdict::Created(path));
    }
    return Ok(Verdict::Missing(path));
  }
  let baseline = image::open(&path).map_err(io::Error::other)?;
  match compare(&baseline, actual, tolerance) {
    Ok(difference) => Ok(Verdict::Matched(difference)),
    Err(_) if update => {
      write(&path)?;
      Ok(Verdict::Updated(path))
    }
    Err(mismatch) => {
      let kept = failures.join(platform());
      fs::create_dir_all(&kept)?;
      let actual_path = kept.join(format!("{name}.actual.png"));
      actual.save(&actual_path).map_err(io::Error::other)?;
      // A size mismatch has no pixels to point at.
      let difference = match mismatch {
        Mismatch::Pixels(_) => {
          let path = kept.join(format!("{name}.difference.png"));
          difference_image(&baseline, actual, tolerance).save(&path).map_err(io::Error::other)?;
          Some(path)
        }
        Mismatch::Size { .. } => None,
      };
      Ok(Verdict::Different { mismatch, actual: actual_path, difference })
    }
  }
}
