//! The Spotify app of this computer: what it is doing and the commands it takes. On macOS it is driven with AppleScript, which needs no
//! Spotify developer account and no sign-in of its own.

use std::{path::PathBuf, time::Duration};
use ws_process::Invocation;

/// The script that runs a command and reports the state.
const SCRIPT: &str = include_str!("spotify.applescript");

/// What separates the fields of the script's answer; track names cannot hold it.
const SEPARATOR: char = '\u{1f}';

/// Long enough for the user to answer the permission question of macOS, which holds the script until then.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What the panel asks of Spotify. Every command also reports the state that follows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
  /// Only reports; never starts Spotify.
  Status,
  /// Starts Spotify without bringing it to the front.
  Open,
  PlayPause,
  Next,
  Previous,
  Shuffle,
  Repeat,
  /// Sets the volume, from 0 to 100.
  Volume(u8),
  /// Plays a `spotify:` address of a track, album, playlist, artist, episode or show.
  PlayLink(String),
}

impl Command {
  /// The arguments the script takes for this command.
  fn arguments(&self) -> Vec<String> {
    let (name, value) = match self {
      Command::Status => ("status", None),
      Command::Open => ("open", None),
      Command::PlayPause => ("play-pause", None),
      Command::Next => ("next", None),
      Command::Previous => ("previous", None),
      Command::Shuffle => ("shuffle", None),
      Command::Repeat => ("repeat", None),
      Command::Volume(volume) => ("volume", Some(volume.to_string())),
      Command::PlayLink(link) => ("play-link", Some(link.clone())),
    };
    std::iter::once(name.to_string()).chain(value).collect()
  }
}

/// The player of a running Spotify.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playback {
  pub playing: bool,
  /// Empty when nothing was played yet.
  pub title: String,
  pub artist: String,
  pub album: String,
  pub duration_seconds: u64,
  pub position_seconds: u64,
  pub volume: u8,
  pub shuffling: bool,
  pub repeating: bool,
  /// The `spotify:` address of the track.
  pub link: String,
}

/// What there is to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
  /// This system has no way to drive Spotify yet.
  Unsupported,
  NotInstalled,
  /// Installed and not running.
  Closed,
  Running(Playback),
  /// The system does not let the app control Spotify.
  Denied,
  /// Anything else that went wrong, in the words of the system.
  Failed(String),
}

/// Something that controls Spotify. The panel only knows this, so its tests need no Spotify.
pub trait Player: Send {
  /// Runs `command` and says what Spotify does after it.
  fn run(&mut self, command: &Command) -> Status;
}

/// Reads the answer of the script. `None` when it is not one.
pub fn parse(output: &str) -> Option<Status> {
  let output = output.trim_end_matches(['\n', '\r']);
  if output == "closed" {
    return Some(Status::Closed);
  }
  let fields: Vec<&str> = output.split(SEPARATOR).collect();
  let [state, title, artist, album, duration, position, volume, shuffling, repeating, link] = fields[..] else { return None };
  Some(Status::Running(Playback {
    playing: state == "playing",
    title: title.to_string(),
    artist: artist.to_string(),
    album: album.to_string(),
    // Spotify reports the length in milliseconds and the position in seconds.
    duration_seconds: duration.parse::<u64>().ok()? / 1000,
    position_seconds: position.parse().ok()?,
    volume: volume.parse().ok()?,
    shuffling: shuffling == "true",
    repeating: repeating == "true",
    link: link.to_string(),
  }))
}

/// Where the application is installed, for the whole computer or for this user.
fn installed() -> bool {
  let user = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications/Spotify.app"));
  std::iter::once(PathBuf::from("/Applications/Spotify.app")).chain(user).any(|path| path.exists())
}

/// The Spotify app of this computer.
#[derive(Default)]
pub struct DesktopPlayer;

impl Player for DesktopPlayer {
  /// Runs the script. A missing application is found out first: a script that names it would make macOS ask where it is.
  fn run(&mut self, command: &Command) -> Status {
    if !cfg!(target_os = "macos") {
      return Status::Unsupported;
    }
    if !installed() {
      return Status::NotInstalled;
    }
    let invocation = Invocation::new("osascript").args(["-e", SCRIPT]).args(command.arguments()).timeout(TIMEOUT).label("Spotify");
    // The state is read every few seconds; those runs stay out of the activity log.
    let invocation = if *command == Command::Status { invocation.routine() } else { invocation };
    match ws_process::run(&invocation, None) {
      Ok(output) if output.success => parse(&output.stdout).unwrap_or_else(|| Status::Failed("Spotify gave an answer that cannot be read.".into())),
      // -1743 is the system's refusal to let one application control another.
      Ok(output) if output.stderr.contains("-1743") => Status::Denied,
      Ok(output) => Status::Failed(output.last_line()),
      Err(failure) => Status::Failed(failure.to_string()),
    }
  }
}
