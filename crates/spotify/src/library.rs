//! What the account has: its playlists, liked songs and listening history, read from the Web API for the full page of the player.

use crate::api::{agent, refusal};
use serde_json::Value;

/// Where the account's own lists are read.
const BASE: &str = "https://api.spotify.com/v1";

/// One thing that can be shown and played: a track, a playlist or an artist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
  /// The `spotify:` address.
  pub uri: String,
  pub name: String,
  /// The artists of a track or the owner of a playlist; empty when there is nothing to say.
  pub detail: String,
  /// The address of the picture; empty when there is none.
  pub cover: String,
  /// The length of a track; zero for everything else.
  pub duration_ms: u64,
}

impl Entry {
  /// Reads one object of the Web API. `None` for the gaps Spotify leaves where something cannot be shown.
  fn read(value: &Value) -> Option<Self> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let uri = value["uri"].as_str()?.to_string();
    // A track carries its picture on its album; playlists and artists carry their own.
    let images = if value["album"]["images"].is_array() { &value["album"]["images"] } else { &value["images"] };
    let artists = value["artists"].as_array().map(|artists| artists.iter().filter_map(|artist| artist["name"].as_str()).collect::<Vec<_>>());
    let detail = artists.map_or_else(|| text(&value["owner"]["display_name"]), |names| names.join(", "));
    Some(Self {
      uri,
      name: text(&value["name"]),
      detail,
      cover: text(&images[0]["url"]),
      duration_ms: value["duration_ms"].as_u64().unwrap_or_default(),
    })
  }
}

/// The entries of a page of an answer. `wrapper` names the field each item holds its object in, when it does not hold it itself.
pub fn entries(answer: &Value, wrapper: Option<&str>) -> Vec<Entry> {
  let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();
  items.iter().filter_map(|item| Entry::read(wrapper.map_or(item, |field| &item[field]))).collect()
}

/// Whether a failure says that the sign-in was not given a permission this read needs, so signing in again would help.
pub fn lacks_permission(error: &str) -> bool {
  error.to_ascii_lowercase().contains("insufficient client scope")
}

/// Reads of the account's lists with one access token. Each gives the first page only.
pub struct Library {
  token: String,
}

impl Library {
  /// Reads with `token`.
  pub fn new(token: String) -> Self {
    Self { token }
  }

  /// One answer of the Web API.
  fn get(&self, path: &str) -> Result<Value, String> {
    let request = agent().get(format!("{BASE}/{path}")).header("Authorization", format!("Bearer {}", self.token));
    let mut response = request.call().map_err(|error| error.to_string())?;
    let status = response.status();
    let body = response.body_mut().read_to_string().map_err(|error| error.to_string())?;
    if !status.is_success() {
      return Err(refusal(status.as_u16(), &body));
    }
    serde_json::from_str(&body).map_err(|error| error.to_string())
  }

  /// The playlists the account owns or follows.
  pub fn playlists(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/playlists?limit=50")?, None))
  }

  /// The liked songs, newest first.
  pub fn liked(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/tracks?limit=50")?, Some("track")))
  }

  /// The tracks of one playlist, by its `spotify:` address.
  pub fn playlist_tracks(&self, uri: &str) -> Result<Vec<Entry>, String> {
    let id = uri.rsplit(':').next().unwrap_or_default();
    Ok(entries(&self.get(&format!("playlists/{}/items?limit=100", crate::auth::encode(id)))?, Some("item")))
  }

  /// What was listened to last, each track once.
  pub fn recent(&self) -> Result<Vec<Entry>, String> {
    let mut tracks = entries(&self.get("me/player/recently-played?limit=30")?, Some("track"));
    let mut seen = std::collections::HashSet::new();
    tracks.retain(|track| seen.insert(track.uri.clone()));
    Ok(tracks)
  }

  /// The artists listened to most.
  pub fn top_artists(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/top/artists?limit=12")?, None))
  }

  /// The tracks listened to most.
  pub fn top_tracks(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/top/tracks?limit=12")?, None))
  }
}
