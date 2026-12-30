//! The rules under which a paired phone sees and drives a browser tab of the computer. The computer's browser is signed in to the
//! user's accounts, so a tab is reachable only while the user shares it, one tab at a time, and nothing is shared at the start. A
//! touch names the picture it was made on and is refused once that picture is old or the page is no longer the one it showed. A
//! page that asks for a password or a payment card is neither pictured nor driven. The application gathers what is on screen; this
//! module decides what of it may leave the computer and encodes it.

use image::{codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde::Deserialize;
use std::{
  collections::{hash_map::DefaultHasher, HashMap},
  hash::{Hash as _, Hasher as _},
  sync::{Arc, Mutex, MutexGuard, PoisonError},
  time::{Duration, Instant},
};

/// The smallest and largest longer side of a sent picture.
const SIDES: (u32, u32) = (240, 1600);

/// The range of a sent picture's quality.
const QUALITIES: (u8, u8) = (20, 90);

/// The most bytes of one picture. A page that does not fit is encoded smaller, so that no frame is larger than a slow link takes.
pub const BROWSER_FRAME_LIMIT: usize = 512 * 1024;

/// How long after its picture was last sent or confirmed a touch is still taken.
pub const BROWSER_FRAME_LIFE: Duration = Duration::from_secs(5);

/// The most characters a phone types with one request.
pub const BROWSER_TEXT_LIMIT: usize = 2_000;

/// The longest address a phone can ask to be opened.
const ADDRESS_LIMIT: usize = 4_000;

/// What the page on screen says of itself, read by the script the application runs in it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct BrowserPageState {
  /// A random name of the document, which a new one does not have.
  pub mark: String,
  pub href: String,
  /// The size of the viewport in the page's own units.
  pub width: u32,
  pub height: u32,
  /// How far the page is scrolled.
  pub x: i64,
  pub y: i64,
  /// Whether the page asks for a password, a one-time code or a payment card.
  pub sensitive: bool,
}

// Telling one page from another.
impl BrowserPageState {
  /// A name of what is on screen, which changes with the document, the address, the viewport and the scroll position.
  pub fn view(&self) -> String {
    let mut hasher = DefaultHasher::new();
    (&self.mark, &self.href, self.width, self.height, self.x, self.y).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
  }
}

/// What is known of one shared tab.
#[derive(Default)]
struct Shared {
  /// The page of the picture the phone was sent last, and when it was last confirmed.
  seen: Option<(BrowserPageState, Instant)>,
  /// Whether a picture is being taken, which one tab does once at a time.
  taking: bool,
}

/// The tabs the user shares with paired phones, by the application's id of each. Kept in memory only.
#[derive(Clone, Default)]
pub struct BrowserShares(Arc<Mutex<HashMap<String, Shared>>>);

/// The right to take one picture of a tab, given back when it is dropped.
pub struct BrowserCapture {
  shares: BrowserShares,
  tab: String,
}

// Ending a capture.
impl Drop for BrowserCapture {
  /// Lets the next picture be taken.
  fn drop(&mut self) {
    if let Some(shared) = self.shares.lock().get_mut(&self.tab) {
      shared.taking = false;
    }
  }
}

// Sharing tabs and judging what a phone does with them.
impl BrowserShares {
  /// The map, whatever happened to another holder of it.
  fn lock(&self) -> MutexGuard<'_, HashMap<String, Shared>> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Lets phones see and drive this tab.
  pub fn share(&self, tab: &str) {
    self.lock().entry(tab.to_string()).or_default();
  }

  /// Ends that, so that the next request for the tab is refused.
  pub fn revoke(&self, tab: &str) {
    self.lock().remove(tab);
  }

  /// Whether the user shares the tab now.
  pub fn is_shared(&self, tab: &str) -> bool {
    self.lock().contains_key(tab)
  }

  /// Takes the one place for a picture of a shared tab; `None` when it is not shared or one is being taken.
  pub fn capture(&self, tab: &str) -> Option<BrowserCapture> {
    let mut held = self.lock();
    let shared = held.get_mut(tab).filter(|shared| !shared.taking)?;
    shared.taking = true;
    Some(BrowserCapture { shares: self.clone(), tab: tab.to_string() })
  }

  /// Notes the page of the picture that is about to be sent and returns its name, which a touch has to give back.
  pub fn saw(&self, tab: &str, state: BrowserPageState) -> Option<String> {
    let view = state.view();
    self.lock().get_mut(tab)?.seen = Some((state, Instant::now()));
    Some(view)
  }

  /// Forgets the last picture, for a tab whose page may not be shown now.
  pub fn hide(&self, tab: &str) {
    if let Some(shared) = self.lock().get_mut(tab) {
      shared.seen = None;
    }
  }

  /// The page a touch on the picture named `view` was made on, while that is the newest picture and not too old.
  pub fn current(&self, tab: &str, view: &str, now: Instant) -> Option<BrowserPageState> {
    let held = self.lock();
    let (state, at) = held.get(tab)?.seen.as_ref()?;
    (state.view() == view && now.saturating_duration_since(*at) <= BROWSER_FRAME_LIFE).then(|| state.clone())
  }
}

/// The address as a phone is shown it: without a login, a query or a fragment, which often carry secrets.
pub fn browser_shown_address(url: &str) -> String {
  let end = url.find(['?', '#']).unwrap_or(url.len());
  let url = &url[..end];
  let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
  let slash = rest.find('/').unwrap_or(rest.len());
  let (host, path) = rest.split_at(slash);
  let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
  format!("{scheme}://{host}{path}")
}

/// The address a phone may have a tab opened on: a web page without a login in it. A bare name gets `https://`, one of the
/// computer itself `http://`.
pub fn browser_address(typed: &str) -> Option<String> {
  let typed = typed.trim();
  if typed.is_empty() || typed.len() > ADDRESS_LIMIT || typed.chars().any(|c| c.is_whitespace() || c.is_control()) {
    return None;
  }
  let url = if typed.contains("://") {
    typed.to_string()
  } else {
    let local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|name| typed.starts_with(name));
    format!("{}://{typed}", if local { "http" } else { "https" })
  };
  let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
  let host = rest.split(['/', '?', '#']).next()?;
  (!host.is_empty() && !host.contains('@') && !host.contains('\\')).then_some(url)
}

/// The part of a picture of a window that shows the page, with everything outside it cut away.
#[derive(Clone, Copy, Debug)]
pub struct BrowserArea {
  /// The width of the pictured window in the units the other fields count in.
  pub window: f32,
  pub x: f32,
  pub y: f32,
  pub width: f32,
  pub height: f32,
}

/// One encoded picture of a page.
pub struct BrowserPicture {
  pub jpeg: Vec<u8>,
  pub width: u32,
  pub height: u32,
}

/// Cuts the page out of a picture of its window and encodes it as a JPEG no larger than `longest` pixels on its longer side and
/// no heavier than [`BROWSER_FRAME_LIMIT`].
pub fn browser_picture(window: &[u8], area: BrowserArea, longest: u32, quality: u8) -> Result<BrowserPicture, String> {
  let failed = |error: image::ImageError| format!("Could not encode the picture of the page: {error}");
  let picture = image::load_from_memory(window).map_err(failed)?;
  let outside = || "The page is not inside the pictured window.".to_string();
  if area.window.is_nan() || area.window <= 0. {
    return Err(outside());
  }
  let scale = picture.width() as f32 / area.window;
  // A float cast to an integer saturates, so a place left of or above the window starts at its edge.
  let pixels = |value: f32| (value * scale).round() as u32;
  let (x, y) = (pixels(area.x), pixels(area.y));
  let width = pixels(area.width).min(picture.width().saturating_sub(x));
  let height = pixels(area.height).min(picture.height().saturating_sub(y));
  if width == 0 || height == 0 {
    return Err(outside());
  }
  let page = picture.crop_imm(x, y, width, height);
  let mut side = longest.clamp(SIDES.0, SIDES.1);
  let quality = quality.clamp(QUALITIES.0, QUALITIES.1);
  loop {
    let sized = if width.max(height) > side { page.resize(side, side, FilterType::Triangle) } else { page.clone() };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&sized.to_rgb8()).map_err(failed)?;
    if jpeg.len() <= BROWSER_FRAME_LIMIT || side <= SIDES.0 {
      return Ok(BrowserPicture { jpeg, width: sized.width(), height: sized.height() });
    }
    side = (side * 3 / 4).max(SIDES.0);
  }
}
