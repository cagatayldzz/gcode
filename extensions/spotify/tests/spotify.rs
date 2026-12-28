//! The Spotify panel against a stand-in player.

use std::sync::{Arc, Mutex};
use ws_extensions::{Effect, Event, Fields, Host, Node, Panel, Repository};
use ws_spotify::{parse, spotify_link, Command, Playback, Player, SpotifyPanel, Status};

/// Records the commands and answers each with the same state.
struct FakePlayer {
  commands: Arc<Mutex<Vec<Command>>>,
  status: Status,
}

impl Player for FakePlayer {
  fn run(&mut self, command: &Command) -> Status {
    self.commands.lock().unwrap().push(command.clone());
    self.status.clone()
  }
}

/// A host the panel asks nothing of.
struct NoHost;

impl Host for NoHost {
  fn repository(&self) -> Option<Repository> {
    None
  }

  fn request(&self, _: &str, _: &str, _: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    Err("no requests".into())
  }
}

/// A panel over a stand-in that reports `status`, already started, with the commands it sends.
fn panel(status: Status) -> (SpotifyPanel, Arc<Mutex<Vec<Command>>>) {
  let commands = Arc::new(Mutex::new(Vec::new()));
  let mut panel = SpotifyPanel::new(FakePlayer { commands: commands.clone(), status });
  panel.update(&Event::Init, &Fields::default(), &NoHost);
  (panel, commands)
}

/// A running Spotify at the given volume.
fn running(volume: u8) -> Status {
  Status::Running(Playback { title: "Song".into(), volume, link: "spotify:track:abc123".into(), playing: true, ..Playback::default() })
}

/// The ids of the buttons of the sidebar.
fn buttons(panel: &SpotifyPanel) -> Vec<String> {
  let mut ids = Vec::new();
  panel.view().sidebar.walk(&mut |node| {
    if let Node::Button { id, .. } = node {
      ids.push(id.clone());
    }
  });
  ids
}

#[test]
fn the_answer_of_the_script_is_read() {
  let answer = ["playing", "Song", "Artist", "Album", "215000", "42", "60", "true", "false", "spotify:track:abc"].join("\u{1f}");
  let Some(Status::Running(playback)) = parse(&format!("{answer}\n")) else { panic!("a running player") };
  assert!(playback.playing && playback.shuffling && !playback.repeating);
  assert_eq!((playback.duration_seconds, playback.position_seconds, playback.volume), (215, 42, 60));
  assert_eq!(parse("closed\n"), Some(Status::Closed));
  assert_eq!(parse("something else"), None);
}

#[test]
fn only_spotify_links_are_played() {
  assert_eq!(spotify_link("https://open.spotify.com/intl-tr/track/abc123?si=x").as_deref(), Some("spotify:track:abc123"));
  assert_eq!(spotify_link(" spotify:playlist:Zz9 ").as_deref(), Some("spotify:playlist:Zz9"));
  for text in ["https://example.com/track/abc", "spotify:user:abc", "spotify:track:", "spotify:track:a\" quit", "song"] {
    assert_eq!(spotify_link(text), None, "{text}");
  }
}

#[test]
fn buttons_send_their_commands_and_the_volume_stays_in_range() {
  let (mut panel, commands) = panel(running(95));
  for id in ["play-pause", "next", "previous", "volume-up", "volume-down"] {
    panel.update(&Event::Click(id.into()), &Fields::default(), &NoHost);
  }
  let expected = [Command::Status, Command::PlayPause, Command::Next, Command::Previous, Command::Volume(100), Command::Volume(85)];
  assert_eq!(*commands.lock().unwrap(), expected);
}

#[test]
fn a_bad_link_is_refused_without_reaching_spotify() {
  let (mut panel, commands) = panel(running(50));
  let fields = Fields([("link".to_string(), "nonsense".to_string())].into());
  let effects = panel.update(&Event::Click("play-link".into()), &fields, &NoHost);
  assert!(matches!(effects[..], [Effect::Error(_)]));
  assert_eq!(commands.lock().unwrap().len(), 1);
}

#[test]
fn the_web_address_of_the_track_is_copied() {
  let (mut panel, _) = panel(running(50));
  let effects = panel.update(&Event::Click("copy-link".into()), &Fields::default(), &NoHost);
  assert!(matches!(&effects[0], Effect::Copy(text) if text == "https://open.spotify.com/track/abc123"));
}

#[test]
fn each_state_offers_its_way_forward() {
  assert_eq!(buttons(&panel(Status::Closed).0), ["open"]);
  assert_eq!(buttons(&panel(Status::NotInstalled).0), ["get"]);
  assert_eq!(buttons(&panel(Status::Denied).0), ["retry"]);
  assert!(panel(Status::NotInstalled).0.refresh_every().is_none());
  assert!(panel(Status::Closed).0.refresh_every().is_some());
}
