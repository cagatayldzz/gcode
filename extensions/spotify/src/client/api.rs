//! The Web API calls the player of the web view cannot make by itself: starting something, moving playback here, shuffle and repeat.

use super::auth::encode;
use serde_json::{json, Value};
use std::time::Duration;

/// Where the player calls go.
const BASE: &str = "https://api.spotify.com/v1/me/player";

/// How long a call may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// An HTTP client that hands refusals back as answers, so that Spotify's own words can be shown.
pub(crate) fn agent() -> ureq::Agent {
  ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(TIMEOUT)).build().into()
}

/// What Spotify said when it refused: the message of its answer, or the status alone.
pub(crate) fn refusal(status: u16, body: &str) -> String {
  let message = serde_json::from_str::<Value>(body).ok().and_then(|answer| {
    // The API nests the message; the token address puts it beside the error code.
    answer["error"]["message"].as_str().or_else(|| answer["error_description"].as_str()).map(str::to_string)
  });
  match message {
    Some(message) => format!("{message} ({status})"),
    None => format!("Spotify refused the request ({status})."),
  }
}

/// The bytes of a cover picture; `None` when it cannot be read.
pub fn picture(address: &str) -> Option<Vec<u8>> {
  let mut response = agent().get(address).call().ok()?;
  if !response.status().is_success() {
    return None;
  }
  response.body_mut().read_to_vec().ok()
}

/// How playback starts over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
  #[default]
  Off,
  /// The whole album or playlist.
  All,
  /// The one track.
  One,
}

impl Repeat {
  /// The choice one more press of the button gives.
  pub fn next(self) -> Self {
    match self {
      Self::Off => Self::All,
      Self::All => Self::One,
      Self::One => Self::Off,
    }
  }

  /// The word of the Web API.
  fn word(self) -> &'static str {
    match self {
      Self::Off => "off",
      Self::All => "context",
      Self::One => "track",
    }
  }
}

/// Calls for one player device with one access token.
pub struct Api {
  token: String,
  device: String,
}

impl Api {
  /// Calls that act on `device`.
  pub fn new(token: String, device: String) -> Self {
    Self { token, device }
  }

  /// Sends a `PUT` to a player address, with a body when the call has one.
  fn put(&self, address: &str, body: Option<Value>) -> Result<(), String> {
    let request = agent().put(address).header("Authorization", format!("Bearer {}", self.token));
    let response = match body {
      Some(body) => request.send_json(body),
      None => request.send_empty(),
    };
    let mut response = response.map_err(|error| error.to_string())?;
    let status = response.status();
    if status.is_success() {
      return Ok(());
    }
    Err(refusal(status.as_u16(), &response.body_mut().read_to_string().unwrap_or_default()))
  }

  /// Plays a `spotify:` address here. A track or episode is a list of one; everything else is a context Spotify walks through.
  pub fn play(&self, link: &str) -> Result<(), String> {
    let single = link.starts_with("spotify:track:") || link.starts_with("spotify:episode:");
    let body = if single { json!({ "uris": [link] }) } else { json!({ "context_uri": link }) };
    self.put(&format!("{BASE}/play?device_id={}", encode(&self.device)), Some(body))
  }

  /// Plays a list of tracks from the one at `start`.
  pub fn play_tracks(&self, uris: &[String], start: usize) -> Result<(), String> {
    let body = json!({ "uris": uris, "offset": { "position": start } });
    self.put(&format!("{BASE}/play?device_id={}", encode(&self.device)), Some(body))
  }

  /// Plays a playlist from one of its tracks, so that the rest of it follows.
  pub fn play_from(&self, context: &str, track: &str) -> Result<(), String> {
    let body = json!({ "context_uri": context, "offset": { "uri": track } });
    self.put(&format!("{BASE}/play?device_id={}", encode(&self.device)), Some(body))
  }

  /// Moves what the account is playing, or last played, to this device and plays it.
  pub fn play_here(&self) -> Result<(), String> {
    self.put(BASE, Some(json!({ "device_ids": [self.device], "play": true })))
  }

  /// Switches shuffling.
  pub fn shuffle(&self, on: bool) -> Result<(), String> {
    self.put(&format!("{BASE}/shuffle?state={on}&device_id={}", encode(&self.device)), None)
  }

  /// Chooses how playback starts over.
  pub fn repeat(&self, repeat: Repeat) -> Result<(), String> {
    self.put(&format!("{BASE}/repeat?state={}&device_id={}", repeat.word(), encode(&self.device)), None)
  }
}
