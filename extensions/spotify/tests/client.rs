//! Links, the sign-in, the page server and the messages of the player, without reaching Spotify.

use ws_spotify::client::{
  answer, authorize_url, code_from_request, entries, history, is_client_id, lacks_permission, spotify_link, web_address, Message, Pkce, Repeat,
};

#[test]
fn only_spotify_links_are_played() {
  assert_eq!(spotify_link("https://open.spotify.com/intl-tr/track/abc123?si=x").as_deref(), Some("spotify:track:abc123"));
  assert_eq!(spotify_link(" spotify:playlist:Zz9 ").as_deref(), Some("spotify:playlist:Zz9"));
  for text in ["https://example.com/track/abc", "spotify:user:abc", "spotify:track:", "spotify:track:a\" quit", "song"] {
    assert_eq!(spotify_link(text), None, "{text}");
  }
  assert_eq!(web_address("spotify:album:abc").as_deref(), Some("https://open.spotify.com/album/abc"));
}

#[test]
fn the_challenge_follows_the_pkce_standard() {
  // The example of RFC 7636, appendix B.
  assert_eq!(Pkce::challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
  let (first, second) = (Pkce::new().unwrap(), Pkce::new().unwrap());
  assert_ne!(first.verifier, second.verifier);
  assert_ne!(first.state, second.state);
  let address = authorize_url("abc", &first);
  assert!(address.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A43821%2Fcallback"));
  assert!(address.contains(&format!("code_challenge={}", first.challenge)));
  assert!(!address.contains(&first.verifier));
}

#[test]
fn only_the_answer_to_this_sign_in_is_accepted() {
  assert_eq!(code_from_request("GET /callback?code=c1&state=s HTTP/1.1", "s"), Some(Ok("c1".into())));
  assert_eq!(code_from_request("GET /callback?error=access_denied&state=s HTTP/1.1", "s"), Some(Err("access_denied".into())));
  assert_eq!(code_from_request("GET /callback?code=c1&state=other HTTP/1.1", "s"), None);
  assert_eq!(code_from_request("GET /favicon.ico HTTP/1.1", "s"), None);
  assert!(is_client_id(&"a1".repeat(16)));
  assert!(!is_client_id("https://open.spotify.com/"));
}

#[test]
fn the_page_server_gives_the_player_and_nothing_else() {
  assert!(answer("GET /player.html HTTP/1.1").starts_with("HTTP/1.1 200"));
  assert!(answer("GET /player.js HTTP/1.1").contains("spotify-player.js"));
  assert!(answer("GET /../secret HTTP/1.1").starts_with("HTTP/1.1 404"));
}

#[test]
fn the_messages_of_the_page_are_read() {
  let state = r#"{"kind":"state","playing":true,"title":"Song","artist":"A","album":"B","cover":"","position_ms":1000,
    "duration_ms":2000,"shuffle":false,"repeat":2,"uri":"spotify:track:abc"}"#;
  let Ok(Message::State(track)) = serde_json::from_str(state) else { panic!("a state") };
  assert_eq!((track.title.as_str(), track.position_ms, track.repeat), ("Song", 1000, 2));
  assert_eq!(serde_json::from_str::<Message>(r#"{"kind":"ready","device":"d"}"#).ok(), Some(Message::Ready { device: "d".into() }));
  assert!(serde_json::from_str::<Message>(r#"{"kind":"other"}"#).is_err());
  assert_eq!(Repeat::Off.next().next().next(), Repeat::Off);
}

#[test]
fn the_lists_of_the_account_are_read() {
  let answer = serde_json::json!({ "items": [
    { "track": { "uri": "spotify:track:a", "name": "Song", "duration_ms": 5, "artists": [{ "name": "A" }, { "name": "B" }],
      "album": { "images": [{ "url": "https://i/a" }] } } },
    { "track": null },
  ] });
  let tracks = entries(&answer, Some("track"));
  assert_eq!(tracks.len(), 1);
  assert_eq!((tracks[0].detail.as_str(), tracks[0].cover.as_str(), tracks[0].duration_ms), ("A, B", "https://i/a", 5));
  let lists = entries(
    &serde_json::json!({ "items": [{ "uri": "spotify:playlist:p", "name": "Mix", "owner": { "display_name": "Me" }, "images": null }] }),
    None,
  );
  assert_eq!((lists[0].detail.as_str(), lists[0].cover.as_str()), ("Me", ""));
  assert!(lacks_permission("Insufficient client scope (403)"));
  assert!(!lacks_permission("Not found (404)"));
}

#[test]
fn the_history_gives_tracks_albums_and_contexts_once_each() {
  let album = serde_json::json!({ "uri": "spotify:album:x", "name": "Record", "artists": [{ "name": "A" }], "images": [
    { "url": "https://i/large", "width": 640 }, { "url": "https://i/middle", "width": 300 }, { "url": "https://i/small", "width": 64 }] });
  let item =
    |track: &str| serde_json::json!({ "track": { "uri": track, "name": "Song", "album": album }, "context": { "uri": "spotify:playlist:p" } });
  let answer = serde_json::json!({ "items": [item("spotify:track:a"), item("spotify:track:b"), item("spotify:track:a")] });
  let history = history(&answer);
  assert_eq!((history.tracks.len(), history.albums.len()), (2, 1));
  assert_eq!(history.contexts, ["spotify:playlist:p"]);
  assert_eq!((history.albums[0].detail.as_str(), history.albums[0].cover.as_str()), ("A", "https://i/middle"));
  let shows = entries(&serde_json::json!({ "items": [{ "show": { "uri": "spotify:show:s", "publisher": "Studio" } }] }), Some("show"));
  assert_eq!(shows[0].detail, "Studio");
}
