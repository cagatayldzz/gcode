//! The addresses that name something Spotify can play.

/// The kinds of things a Spotify address can name and that can be played.
const KINDS: [&str; 6] = ["track", "album", "playlist", "artist", "episode", "show"];

/// The `spotify:` address of what a pasted text names: such an address itself, or a link of the web player. `None` for anything else, so
/// that only well formed addresses are handed to Spotify.
pub fn spotify_link(text: &str) -> Option<String> {
  let text = text.trim();
  let (kind, id) = match text.strip_prefix("spotify:") {
    Some(rest) => rest.split_once(':')?,
    None => {
      let path = text.strip_prefix("https://open.spotify.com/")?;
      let path = path.split(['?', '#']).next()?;
      // A shared link may start with the language of the page ("intl-tr/track/…").
      let path = match path.split_once('/') {
        Some((first, rest)) if first.starts_with("intl-") => rest,
        _ => path,
      };
      path.trim_end_matches('/').split_once('/')?
    }
  };
  let plain = !id.is_empty() && id.chars().all(|letter| letter.is_ascii_alphanumeric());
  (KINDS.contains(&kind) && plain).then(|| format!("spotify:{kind}:{id}"))
}

/// The web address of a `spotify:` one, which also opens for people who do not have the app.
pub fn web_address(link: &str) -> Option<String> {
  let link = spotify_link(link)?;
  let rest = link.strip_prefix("spotify:")?;
  Some(format!("https://open.spotify.com/{}", rest.replace(':', "/")))
}
