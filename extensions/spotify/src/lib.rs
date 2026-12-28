//! Spotify: what the Spotify app of this computer is playing, with its controls, in the sidebar.

mod player;

pub use player::{parse, Command, DesktopPlayer, Playback, Player, Status};

use std::{sync::Arc, time::Duration};
use ws_extensions::{ButtonStyle, ContractVersion, Effect, Event, Extension, Fields, Host, Info, Node, Panel, PanelSpec, TextStyle, Tone, View};

/// How often the view is read again while it is shown.
const REFRESH_EVERY: Duration = Duration::from_secs(3);

/// How much one press of a volume button changes.
const VOLUME_STEP: u8 = 10;

/// The kinds of things a Spotify address can name and that can be played.
const KINDS: [&str; 6] = ["track", "album", "playlist", "artist", "episode", "show"];

/// What the extension is.
const INFO: Info =
  Info::new("spotify", "Spotify", "What Spotify is playing, with its controls, beside your code.", "gcode", "0.1.0", "icons/music.svg")
    .contributes(&["Activity bar: Spotify"])
    .requires(ContractVersion::new(1, 7));

/// The extension itself.
struct Spotify;

impl Extension for Spotify {
  /// What the extension is.
  fn info(&self) -> &Info {
    &INFO
  }

  /// The button of the activity bar with the player in its sidebar.
  fn panel(&self) -> Option<PanelSpec> {
    Some(PanelSpec { id: "player", title: "Spotify", icon: "icons/music.svg", create: || Box::new(SpotifyPanel::new(DesktopPlayer)) })
  }
}

/// The extension, for the registry of the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Spotify)
}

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

/// `m:ss`, the way a player writes a time.
fn clock(seconds: u64) -> String {
  format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// A button that is only an icon, named by its tooltip.
fn control(id: &str, icon: &str, tooltip: &str) -> Node {
  Node::button(id).icon(icon).tooltip(tooltip).button_style(ButtonStyle::Ghost)
}

/// The state of the player view.
pub struct SpotifyPanel {
  player: Box<dyn Player>,
  /// `None` until Spotify was asked for the first time.
  status: Option<Status>,
}

impl SpotifyPanel {
  /// A panel that drives `player` and has not asked it anything yet.
  pub fn new(player: impl Player + 'static) -> Self {
    Self { player: Box::new(player), status: None }
  }

  /// The player as it was last read, when Spotify is running.
  fn playback(&self) -> Option<&Playback> {
    match &self.status {
      Some(Status::Running(playback)) => Some(playback),
      _ => None,
    }
  }

  /// The command a button stands for, if it is one of them.
  fn command_for(&self, id: &str) -> Option<Command> {
    let volume = self.playback().map(|playback| playback.volume);
    Some(match id {
      "retry" => Command::Status,
      "open" => Command::Open,
      "play-pause" => Command::PlayPause,
      "next" => Command::Next,
      "previous" => Command::Previous,
      "shuffle" => Command::Shuffle,
      "repeat" => Command::Repeat,
      "volume-down" => Command::Volume(volume?.saturating_sub(VOLUME_STEP)),
      "volume-up" => Command::Volume(volume?.saturating_add(VOLUME_STEP).min(100)),
      _ => return None,
    })
  }

  /// The view of a running Spotify: what plays, the controls, and a field to play a link.
  fn player_view(playback: &Playback) -> Vec<Node> {
    let mut nodes = Vec::new();
    if playback.title.is_empty() {
      nodes.push(Node::empty("Nothing is playing", "Start something in Spotify, or paste a link below."));
    } else {
      nodes.push(Node::text(&playback.title).style(TextStyle::Bold));
      nodes.push(Node::text(&playback.artist));
      nodes.push(Node::text(&playback.album).style(TextStyle::Small).tone(Tone::Muted));
      let time = format!("{} / {}", clock(playback.position_seconds), clock(playback.duration_seconds));
      nodes.push(Node::text(time).style(TextStyle::Small).tone(Tone::Muted));
    }
    let toggle = |id, icon, tooltip, on| control(id, icon, tooltip).button_style(if on { ButtonStyle::Primary } else { ButtonStyle::Ghost });
    let (icon, tooltip) = if playback.playing { ("icons/pause.svg", "Pause") } else { ("icons/play.svg", "Play") };
    nodes.push(
      Node::row([
        toggle("shuffle", "icons/shuffle.svg", "Shuffle", playback.shuffling),
        control("previous", "icons/skip-back.svg", "Previous track"),
        control("play-pause", icon, tooltip),
        control("next", "icons/skip-forward.svg", "Next track"),
        toggle("repeat", "icons/repeat.svg", "Repeat", playback.repeating),
      ])
      .center(),
    );
    let mut extras = vec![
      control("volume-down", "icons/volume-1.svg", "Volume down"),
      Node::text(format!("{}%", playback.volume)).style(TextStyle::Small).tone(Tone::Muted),
      control("volume-up", "icons/volume-2.svg", "Volume up"),
    ];
    if spotify_link(&playback.link).is_some() {
      extras.push(control("copy-link", "icons/link.svg", "Copy link"));
    }
    nodes.push(Node::row(extras).center());
    nodes.push(Node::divider());
    nodes.push(Node::input("link").placeholder("Paste a Spotify link"));
    nodes.push(Node::button("play-link").label("Play link").icon("icons/play.svg"));
    nodes
  }
}

impl Panel for SpotifyPanel {
  /// Turns a press into a command, or reads the state again. Nothing here needs the project, so an untrusted one changes nothing.
  fn update(&mut self, event: &Event, fields: &Fields, _: &dyn Host) -> Vec<Effect> {
    let command = match event {
      Event::Init | Event::Refresh => Command::Status,
      Event::Click(id) if id == "play-link" || id == "enter:link" => match spotify_link(fields.get("link")) {
        Some(link) => Command::PlayLink(link),
        None => return vec![Effect::Error("That is not a Spotify link.".into())],
      },
      Event::Click(id) if id == "copy-link" => {
        // The web address opens for people who do not have the app, which the `spotify:` one does not.
        let link = self.playback().and_then(|playback| spotify_link(&playback.link));
        return match link.as_deref().and_then(|link| link.strip_prefix("spotify:")) {
          Some(rest) => {
            vec![Effect::Copy(format!("https://open.spotify.com/{}", rest.replace(':', "/"))), Effect::Notify("Link copied.".into())]
          }
          None => Vec::new(),
        };
      }
      Event::Click(id) if id == "get" => return vec![Effect::OpenUrl("https://www.spotify.com/download/".into())],
      Event::Click(id) => match self.command_for(id) {
        Some(command) => command,
        None => return Vec::new(),
      },
      _ => return Vec::new(),
    };
    self.status = Some(self.player.run(&command));
    Vec::new()
  }

  /// The player, or what stands in the way of it.
  fn view(&self) -> View {
    let nodes = match &self.status {
      None => vec![Node::skeleton(3)],
      Some(Status::Running(playback)) => Self::player_view(playback),
      Some(Status::Closed) => vec![
        Node::empty("Spotify is not open", "Open it to see what is playing."),
        Node::button("open").label("Open Spotify").button_style(ButtonStyle::Primary),
      ],
      Some(Status::NotInstalled) => vec![
        Node::empty("Spotify is not installed", "This view controls the Spotify app of this computer."),
        Node::button("get").label("Get Spotify").button_style(ButtonStyle::Primary),
      ],
      Some(Status::Unsupported) => vec![Node::empty("Not available here yet", "Spotify can only be controlled on macOS for now.")],
      Some(Status::Denied) => vec![
        Node::empty("Spotify cannot be controlled", "Allow it in System Settings, under Privacy & Security, Automation."),
        Node::button("retry").label("Try again"),
      ],
      Some(Status::Failed(message)) => {
        vec![Node::empty("Spotify did not answer", message.clone()), Node::button("retry").label("Try again")]
      }
    };
    View::sidebar(Node::column(nodes).pad())
  }

  /// Keeps the track and the time current; a system without Spotify is not asked again and again.
  fn refresh_every(&self) -> Option<Duration> {
    (!matches!(self.status, Some(Status::Unsupported | Status::NotInstalled))).then_some(REFRESH_EVERY)
  }
}
