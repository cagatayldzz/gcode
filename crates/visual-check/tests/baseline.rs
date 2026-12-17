//! Checks that a screenshot is compared with the baseline of its platform, and that a regression is told from noise.

use image::{DynamicImage, Rgba, RgbaImage};
use ws_visual_check::{baseline_path, check, compare, platform, Mismatch, Tolerance, Verdict};

/// A flat gray screenshot.
fn screenshot(width: u32, height: u32) -> DynamicImage {
  DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba([40, 40, 40, 255])))
}

/// The same screenshot with `count` pixels changed by `amount` in every color channel.
fn changed(count: u32, amount: u8) -> DynamicImage {
  let mut image = screenshot(100, 100).to_rgba8();
  for x in 0..count {
    image.put_pixel(x % 100, x / 100, Rgba([40 + amount, 40 + amount, 40 + amount, 255]));
  }
  DynamicImage::ImageRgba8(image)
}

#[test]
fn small_noise_matches_and_a_real_change_does_not() {
  let tolerance = Tolerance::default();
  // Every pixel off by one step is anti-aliasing, not a change.
  let noise = compare(&screenshot(100, 100), &changed(10_000, 1), tolerance).unwrap();
  assert_eq!((noise.pixels, noise.largest), (0, 1));
  // A few pixels well off are a change once they pass the share the tolerance allows.
  assert!(compare(&screenshot(100, 100), &changed(5, 40), tolerance).is_ok(), "5 of 10000 pixels is 0.05%, under the 0.1% allowed");
  assert!(compare(&screenshot(100, 100), &changed(20, 40), tolerance).is_err(), "20 of 10000 pixels is 0.2%");
  assert!(compare(&screenshot(100, 100), &changed(20, 40), Tolerance { channel: 2, ratio: 0.01 }).is_ok());
  let Err(Mismatch::Pixels(difference)) = compare(&screenshot(100, 100), &changed(500, 40), tolerance) else { panic!("expected a pixel mismatch") };
  assert_eq!((difference.pixels, difference.largest), (500, 40));
  assert!((difference.ratio - 0.05).abs() < 1e-9);
}

#[test]
fn a_screenshot_of_another_size_is_not_compared_pixel_by_pixel() {
  let mismatch = compare(&screenshot(100, 100), &screenshot(100, 101), Tolerance::default()).unwrap_err();
  assert_eq!(mismatch, Mismatch::Size { baseline: (100, 100), actual: (100, 101) });
  assert!(mismatch.to_string().contains("100x101"));
}

#[test]
fn a_missing_baseline_fails_until_it_is_written_on_purpose() {
  let (baselines, failures) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let shot = screenshot(20, 20);
  let verdict = check(baselines.path(), failures.path(), "welcome", &shot, Tolerance::default(), false).unwrap();
  assert_eq!(verdict, Verdict::Missing(baseline_path(baselines.path(), platform(), "welcome")));
  assert!(!verdict.passed());
  // Updating writes it for this platform only; another platform's folder stays empty.
  let created = check(baselines.path(), failures.path(), "welcome", &shot, Tolerance::default(), true).unwrap();
  assert!(created.passed() && matches!(created, Verdict::Created(_)));
  assert!(baseline_path(baselines.path(), platform(), "welcome").is_file());
  assert!(!baseline_path(baselines.path(), "another-system", "welcome").exists());
  assert!(check(baselines.path(), failures.path(), "welcome", &shot, Tolerance::default(), false).unwrap().passed());
}

#[test]
fn a_regression_leaves_the_screenshot_and_an_image_of_the_difference() {
  let (baselines, failures) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  check(baselines.path(), failures.path(), "editor", &screenshot(100, 100), Tolerance::default(), true).unwrap();
  let verdict = check(baselines.path(), failures.path(), "editor", &changed(500, 40), Tolerance::default(), false).unwrap();
  let Verdict::Different { mismatch, actual, difference } = verdict else { panic!("expected a difference") };
  assert!(matches!(mismatch, Mismatch::Pixels(_)));
  assert!(actual.is_file());
  // Changed pixels are red in the image of the difference.
  let marked = image::open(difference.unwrap()).unwrap().to_rgba8();
  assert_eq!(marked.get_pixel(0, 0), &Rgba([255, 0, 0, 255]));
  assert_ne!(marked.get_pixel(99, 99), &Rgba([255, 0, 0, 255]));
  // The baseline itself is untouched.
  assert!(check(baselines.path(), failures.path(), "editor", &screenshot(100, 100), Tolerance::default(), false).unwrap().passed());
}

#[test]
fn a_name_cannot_leave_the_baseline_folder() {
  let (baselines, failures) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  for name in ["", "../escape", "a/b", ".hidden", "with space"] {
    assert!(check(baselines.path(), failures.path(), name, &screenshot(2, 2), Tolerance::default(), true).is_err(), "{name:?}");
  }
}
