//! What the account has: its playlists, liked songs and listening history, read from the Web API for the full page of the player.

use super::api::{agent, refusal};
use serde_json::Value;
use std::collections::HashSet;

/// Where the account's own lists are read.
const BASE: &str = "https://api.spotify.com/v1";

/// The narrowest picture, in pixels, that still looks sharp on a card.
const CARD_PICTURE: u64 = 160;

/// One thing that can be shown and played: a track, a playlist, an album, an artist, a show or an episode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
  /// The `spotify:` address.
  pub uri: String,
  pub name: String,
  /// The artists of a track or album, the owner of a playlist or the publisher of a show; empty when there is nothing to say.
  pub detail: String,
  /// The address of the picture; empty when there is none.
  pub cover: String,
  /// The length of a track or episode; zero for everything else.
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
    // A playlist names its owner and a show its publisher.
    let other = || value["owner"]["display_name"].as_str().or_else(|| value["publisher"].as_str()).unwrap_or_default().to_string();
    let detail = artists.map_or_else(other, |names| names.join(", "));
    Some(Self {
      uri,
      name: text(&value["name"]),
      detail,
      cover: card_picture(images),
      duration_ms: value["duration_ms"].as_u64().unwrap_or_default(),
    })
  }
}

/// The smallest picture that still fills a card, so that a page of them does not hold the largest ones in memory. Spotify lists them
/// widest first and may leave the width out.
fn card_picture(images: &Value) -> String {
  let images = images.as_array().map(Vec::as_slice).unwrap_or_default();
  let fitting = images.iter().rev().find(|image| image["width"].as_u64().is_some_and(|width| width >= CARD_PICTURE));
  fitting.or_else(|| images.first()).and_then(|image| image["url"].as_str()).unwrap_or_default().to_string()
}

/// The entries of a page of an answer. `wrapper` names the field each item holds its object in, when it does not hold it itself.
pub fn entries(answer: &Value, wrapper: Option<&str>) -> Vec<Entry> {
  let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();
  items.iter().filter_map(|item| Entry::read(wrapper.map_or(item, |field| &item[field]))).collect()
}

/// What was listened to lately.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
  /// The tracks, newest first, each once.
  pub tracks: Vec<Entry>,
  /// The albums those tracks are on, newest first, each once.
  pub albums: Vec<Entry>,
  /// The addresses of the lists they were played from, newest first, each once.
  pub contexts: Vec<String>,
}

/// Reads the answer of the recently played tracks.
pub fn history(answer: &Value) -> History {
  let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();
  History {
    tracks: unique(entries(answer, Some("track"))),
    albums: unique(items.iter().filter_map(|item| Entry::read(&item["track"]["album"])).collect()),
    contexts: {
      let mut seen = HashSet::new();
      items.iter().filter_map(|item| item["context"]["uri"].as_str()).filter(|uri| seen.insert(*uri)).map(str::to_string).collect()
    },
  }
}

/// The entries without the repeats, in their first places.
fn unique(mut entries: Vec<Entry>) -> Vec<Entry> {
  let mut seen = HashSet::new();
  entries.retain(|entry| seen.insert(entry.uri.clone()));
  entries
}

/// Who is signed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
  /// The name shown to others, which is also how playlists name their owner.
  pub name: String,
}

/// How far back the most played tracks are counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
  /// About the last four weeks.
  Month,
  /// About a year.
  Year,
}

/// The part of an address that names one thing: the id at its end, safe for a path.
fn id(uri: &str) -> String {
  super::auth::encode(uri.rsplit(':').next().unwrap_or_default())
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

  /// Who is signed in.
  pub fn profile(&self) -> Result<Profile, String> {
    Ok(Profile { name: self.get("me")?["display_name"].as_str().unwrap_or_default().to_string() })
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
    Ok(entries(&self.get(&format!("playlists/{}/items?limit=100", id(uri)))?, Some("item")))
  }

  /// The tracks of one album.
  pub fn album_tracks(&self, uri: &str) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get(&format!("albums/{}/tracks?limit=50", id(uri)))?, None))
  }

  /// The newest episodes of one show.
  pub fn episodes(&self, uri: &str) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get(&format!("shows/{}/episodes?limit=50", id(uri)))?, None))
  }

  /// What was listened to lately.
  pub fn history(&self) -> Result<History, String> {
    Ok(history(&self.get("me/player/recently-played?limit=50")?))
  }

  /// The artists listened to most.
  pub fn top_artists(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/top/artists?limit=20")?, None))
  }

  /// The tracks listened to most over `span`.
  pub fn top_tracks(&self, span: Span) -> Result<Vec<Entry>, String> {
    let range = match span {
      Span::Month => "short_term",
      Span::Year => "long_term",
    };
    Ok(entries(&self.get(&format!("me/top/tracks?limit=20&time_range={range}"))?, None))
  }

  /// The albums and singles of one artist.
  pub fn artist_albums(&self, uri: &str) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get(&format!("artists/{}/albums?include_groups=album,single&limit=10", id(uri)))?, None))
  }

  /// The albums the account saved.
  pub fn saved_albums(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/albums?limit=50")?, Some("album")))
  }

  /// The podcasts the account saved.
  pub fn shows(&self) -> Result<Vec<Entry>, String> {
    Ok(entries(&self.get("me/shows?limit=50")?, Some("show")))
  }
}
