//! The rules under which a paired phone sees and drives a shared browser tab.

use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder as _, Rgb, RgbImage};
use serde_json::json;
use std::time::{Duration, Instant};
use ws_remote::{
  browser_address, browser_picture, browser_shown_address, BrowserAction, BrowserArea, BrowserInput, BrowserPageState, BrowserShares, Method,
  BROWSER_FRAME_LIFE, BROWSER_FRAME_LIMIT,
};

/// A page as the computer reads it, scrolled to `y`.
fn page(y: i64) -> BrowserPageState {
  BrowserPageState { mark: "one".into(), href: "https://example.com/".into(), width: 800, height: 600, x: 0, y, sensitive: false }
}

/// A PNG of a window of this size.
fn png(image: &RgbImage) -> Vec<u8> {
  let mut bytes = Vec::new();
  PngEncoder::new(&mut bytes).write_image(image, image.width(), image.height(), ExtendedColorType::Rgb8).unwrap();
  bytes
}

#[test]
fn nothing_is_shared_until_a_tab_is_switched_on_and_revoking_ends_it() {
  let shares = BrowserShares::default();
  assert!(!shares.is_shared("1"));
  // A tab that is not shared keeps no picture and can take none.
  assert!(shares.saw("1", page(0)).is_none());
  assert!(shares.capture("1").is_none());
  shares.share("1");
  let view = shares.saw("1", page(0)).unwrap();
  assert!(shares.current("1", &view, Instant::now()).is_some());
  // Another tab is not reached by the name of this one's picture.
  shares.share("2");
  assert!(shares.current("2", &view, Instant::now()).is_none());
  shares.revoke("1");
  assert!(!shares.is_shared("1") && shares.current("1", &view, Instant::now()).is_none());
}

#[test]
fn a_touch_on_an_old_or_replaced_picture_is_refused() {
  let shares = BrowserShares::default();
  shares.share("1");
  let view = shares.saw("1", page(0)).unwrap();
  let now = Instant::now();
  assert!(shares.current("1", &view, now + BROWSER_FRAME_LIFE + Duration::from_secs(1)).is_none());
  let scrolled = shares.saw("1", page(40)).unwrap();
  assert_ne!(view, scrolled);
  assert!(shares.current("1", &view, now).is_none());
  assert_eq!(shares.current("1", &scrolled, now), Some(page(40)));
  // A page that may not be shown takes its picture back.
  shares.hide("1");
  assert!(shares.current("1", &scrolled, now).is_none());
}

#[test]
fn one_picture_of_a_tab_is_taken_at_a_time() {
  let shares = BrowserShares::default();
  shares.share("1");
  let first = shares.capture("1").unwrap();
  assert!(shares.capture("1").is_none());
  drop(first);
  assert!(shares.capture("1").is_some());
}

#[test]
fn addresses_lose_their_secrets_and_only_web_pages_are_opened() {
  assert_eq!(browser_shown_address("https://me:secret@example.com/a/b?code=1#token"), "https://example.com/a/b");
  assert_eq!(browser_shown_address("about:blank"), "about:blank");
  assert_eq!(browser_address("example.com/x").as_deref(), Some("https://example.com/x"));
  assert_eq!(browser_address("localhost:5173").as_deref(), Some("http://localhost:5173"));
  for refused in ["", "file:///etc/hosts", "javascript://x", "https://me@example.com", "https://", "two words"] {
    assert_eq!(browser_address(refused), None, "{refused}");
  }
}

#[test]
fn a_picture_holds_the_page_only_and_is_bounded() {
  // The page is the lower right quarter of a window pictured at twice its size.
  let window = RgbImage::from_fn(400, 200, |x, y| if x >= 200 && y >= 100 { Rgb([0, 200, 0]) } else { Rgb([200, 0, 0]) });
  let area = BrowserArea { window: 200., x: 100., y: 50., width: 100., height: 50. };
  let taken = browser_picture(&png(&window), area, 1600, 80).unwrap();
  assert_eq!((taken.width, taken.height), (200, 100));
  let cut = image::load_from_memory(&taken.jpeg).unwrap().to_rgb8();
  assert!(cut.pixels().all(|pixel| pixel[1] > 150 && pixel[0] < 80), "nothing around the page is sent");
  let outside = BrowserArea { x: 500., ..area };
  assert!(browser_picture(&png(&window), outside, 1600, 80).is_err());

  // Noise compresses badly, and is made smaller until it fits.
  let noise = RgbImage::from_fn(2400, 1600, |x, y| {
    let mixed = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).wrapping_mul(2_246_822_519);
    Rgb([(mixed >> 8) as u8, (mixed >> 16) as u8, (mixed >> 24) as u8])
  });
  let area = BrowserArea { window: 2400., x: 0., y: 0., width: 2400., height: 1600. };
  let taken = browser_picture(&png(&noise), area, 4000, 90).unwrap();
  assert!(taken.jpeg.len() <= BROWSER_FRAME_LIMIT && taken.width <= 1600);
}

#[test]
fn reads_what_a_phone_asks_of_a_tab() {
  let read = |value| serde_json::from_value::<Method>(value).unwrap();
  let asked = read(json!({ "method": "browser", "tab": "7", "action": "select" }));
  assert_eq!(asked, Method::Browser { tab: "7".into(), action: BrowserAction::Select });
  let asked = read(json!({ "method": "browser_input", "tab": "7", "view": "v", "kind": "scroll", "x": 1, "y": 2, "dx": 0, "dy": -3 }));
  assert_eq!(asked, Method::BrowserInput { tab: "7".into(), view: "v".into(), input: BrowserInput::Scroll { x: 1, y: 2, dx: 0, dy: -3 } });
  // Nothing runs a script of the phone's.
  assert!(serde_json::from_value::<Method>(json!({ "method": "browser", "tab": "7", "action": "evaluate", "script": "1" })).is_err());
}
