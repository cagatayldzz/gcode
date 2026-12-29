//! What the player page reports to the app, as JSON.

use serde::Deserialize;

/// The track the player of the page holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Track {
  pub playing: bool,
  pub title: String,
  pub artist: String,
  pub album: String,
  /// The address of the cover picture; empty when there is none.
  pub cover: String,
  pub position_ms: u64,
  pub duration_ms: u64,
  pub shuffle: bool,
  /// 0 off, 1 the context, 2 the track: the numbers of the Web Playback SDK.
  pub repeat: u8,
  /// The `spotify:` address of the track.
  pub uri: String,
}

/// One message of the page.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
  /// The script of Spotify's player has loaded and can be started.
  Loaded,
  /// The player asks for an access token.
  Token,
  /// The player is a device of the account now, under this id.
  Ready { device: String },
  /// The device went offline.
  Offline,
  /// What plays here.
  State(Track),
  /// Nothing plays on this device.
  Idle,
  /// The player cannot go on; `code` is the SDK's name of the failure.
  Error { code: String, message: String },
}
