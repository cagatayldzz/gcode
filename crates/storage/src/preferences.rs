//! Defines profile preferences and the defaults used when stored values are missing or invalid.

use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, BTreeSet},
  io,
  path::{Path, PathBuf},
};

/// A feature that is not part of the product yet: it is off until the user turns it on in Settings → Experimental, and it may change
/// or go away. A new feature that is not settled starts here; one that proves itself moves out of this list into the product.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Experiment {
  /// Move the terminal panel by dragging its top edge onto a side of the window.
  TerminalDragDock,
  /// Write who last changed the cursor's line after its text.
  InlineBlame,
  /// Keep the headers of the blocks around the first visible line above the text.
  StickyScroll,
}

impl Experiment {
  /// Every experiment, in the order Settings lists them.
  pub const ALL: &'static [Experiment] = &[Self::TerminalDragDock, Self::InlineBlame, Self::StickyScroll];

  /// The persisted name of the experiment.
  pub fn id(self) -> &'static str {
    match self {
      Self::TerminalDragDock => "terminal_drag_dock",
      Self::InlineBlame => "inline_blame",
      Self::StickyScroll => "sticky_scroll",
    }
  }

  /// The name Settings shows.
  pub fn title(self) -> &'static str {
    match self {
      Self::TerminalDragDock => "Drag the terminal to a side",
      Self::InlineBlame => "Inline blame",
      Self::StickyScroll => "Sticky scroll",
    }
  }

  /// What Settings says the experiment does.
  pub fn description(self) -> &'static str {
    match self {
      Self::InlineBlame => "Writes who last changed the line with the cursor, and when, after its text.",
      Self::StickyScroll => "Keeps the lines that open the current function or block in sight above the text. Off for large files.",
      Self::TerminalDragDock => {
        "Shows a grip at the top of the terminal panel. Drag it onto Full area, Below the editor or Right of the editor to move the panel. The Layout commands work without it."
      }
    }
  }

  /// Decode a persisted name; a name of an experiment that no longer exists gives `None` and is dropped.
  fn from_id(id: &str) -> Option<Self> {
    Self::ALL.iter().copied().find(|experiment| experiment.id() == id)
  }
}

/// Where the terminal panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalDock {
  /// A panel at the right of the editor.
  #[default]
  Right,
  /// A panel under the editor.
  Bottom,
  /// The whole area under the title band.
  Full,
}

impl TerminalDock {
  /// Encode the side as its persisted setting name.
  fn name(self) -> &'static str {
    match self {
      Self::Right => "right",
      Self::Bottom => "bottom",
      Self::Full => "full",
    }
  }

  /// Decode a side and use the default for unknown values.
  fn from_name(name: &str) -> Self {
    match name {
      "bottom" => Self::Bottom,
      "full" => Self::Full,
      _ => Self::Right,
    }
  }
}

/// Which colors the interface uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
  /// Follow the system appearance.
  #[default]
  System,
  Light,
  Dark,
}

impl ThemeChoice {
  /// Encode the theme choice as its persisted setting name.
  fn name(self) -> &'static str {
    match self {
      Self::System => "system",
      Self::Light => "light",
      Self::Dark => "dark",
    }
  }

  /// Decode a theme setting and use the default for unknown values.
  fn from_name(name: &str) -> Self {
    match name {
      "light" => Self::Light,
      "dark" => Self::Dark,
      _ => Self::System,
    }
  }
}

/// Which set of colors the light and dark appearances are painted with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteChoice {
  /// The GitHub Default colors.
  #[default]
  GitHub,
  /// Neutral grays: Carbon Light and Carbon Dark.
  Carbon,
  /// The product's own colors: near-black and white surfaces with a blue accent.
  Own,
}

impl PaletteChoice {
  /// Encode the palette as its persisted setting name.
  fn name(self) -> &'static str {
    match self {
      Self::GitHub => "github",
      Self::Carbon => "carbon",
      Self::Own => "own",
    }
  }

  /// Decode a palette setting and use the default for unknown values.
  fn from_name(name: &str) -> Self {
    match name {
      "carbon" => Self::Carbon,
      "own" => Self::Own,
      _ => Self::GitHub,
    }
  }
}

/// Which fonts the interface and the code use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontChoice {
  /// Geist and Geist Mono, bundled.
  #[default]
  Geist,
  /// Inter for the interface, bundled; code stays in Geist Mono, which Inter has no counterpart for.
  Inter,
  /// What GitHub shows: the system's interface font and Menlo.
  GitHub,
}

impl FontChoice {
  /// Encode the font choice with its stable setting name.
  fn name(self) -> &'static str {
    match self {
      Self::Geist => "geist",
      Self::Inter => "inter",
      Self::GitHub => "github",
    }
  }

  /// Decode a font setting and use the default for unknown values.
  fn from_name(name: &str) -> Self {
    match name {
      "inter" => Self::Inter,
      "github" => Self::GitHub,
      _ => Self::Geist,
    }
  }

  /// The family of the interface text.
  pub fn sans_family(self) -> &'static str {
    match self {
      Self::Geist => "Geist",
      Self::Inter => "Inter",
      Self::GitHub => ".SystemUIFont",
    }
  }

  /// The family of code and of the terminals.
  pub fn mono_family(self) -> &'static str {
    match self {
      Self::Geist | Self::Inter => "Geist Mono",
      Self::GitHub => "Menlo",
    }
  }
}

/// The range of the window's opacity, in percent. Lower than this the text stops being readable over a busy desktop.
pub const MIN_WINDOW_OPACITY: u32 = 40;
pub const MAX_WINDOW_OPACITY: u32 = 100;

/// The smallest and largest configurable font sizes, in pixels.
pub const FONT_SIZES: std::ops::RangeInclusive<u32> = 9..=24;

/// The shortest and longest history a terminal can be set to keep, in lines.
pub const TERMINAL_SCROLLBACK: std::ops::RangeInclusive<u32> = 100..=100_000;

/// The history a terminal keeps when the user has not chosen.
pub const DEFAULT_TERMINAL_SCROLLBACK: u32 = 10_000;

/// The size of code when the user has not chosen one.
pub const DEFAULT_CODE_FONT_SIZE: u32 = 13;

/// The default font size of file and folder names in Explorer.
pub const DEFAULT_EXPLORER_FONT_SIZE: u32 = 14;

/// How the activity bar (the column of buttons at the left edge) is arranged: the order of its buttons and the ones the user
/// hid. Buttons are named by id; ids the bar does not know are ignored and new ones come after the saved ones, so a version that
/// adds a button does not need to migrate anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityBarLayout {
  pub order: Vec<String>,
  pub hidden: Vec<String>,
}

impl ActivityBarLayout {
  /// Every button of `all`, in the saved order (hidden ones included); buttons not saved yet follow in their default order.
  pub fn arranged<'a>(&self, all: &[&'a str]) -> Vec<&'a str> {
    let mut arranged: Vec<&'a str> = self.order.iter().filter_map(|id| all.iter().copied().find(|known| known == id)).collect();
    arranged.dedup_by(|a, b| a == b);
    for id in all {
      if !arranged.contains(id) {
        arranged.push(id);
      }
    }
    arranged
  }

  /// The buttons to show, in order.
  pub fn visible<'a>(&self, all: &[&'a str]) -> Vec<&'a str> {
    self.arranged(all).into_iter().filter(|id| !self.is_hidden(id)).collect()
  }

  /// Check whether the user hid the activity button identified by this key.
  pub fn is_hidden(&self, id: &str) -> bool {
    self.hidden.iter().any(|hidden| hidden == id)
  }

  /// Update the stored visibility of an activity button.
  pub fn set_hidden(&mut self, id: &str, hidden: bool) {
    self.hidden.retain(|other| other != id);
    if hidden {
      self.hidden.push(id.to_owned());
    }
  }

  /// Moves a button up (`-1`) or down (`1`) among all of `all`, hidden ones included, so the order stays what the settings list
  /// shows.
  pub fn move_by(&mut self, all: &[&str], id: &str, delta: isize) {
    let mut arranged: Vec<String> = self.arranged(all).into_iter().map(str::to_owned).collect();
    let Some(from) = arranged.iter().position(|other| other == id) else { return };
    let to = from.saturating_add_signed(delta).min(arranged.len() - 1);
    let moved = arranged.remove(from);
    arranged.insert(to, moved);
    self.order = arranged;
  }
}

/// The user's settings (`preferences.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
  pub theme: ThemeChoice,
  /// The colors of each appearance.
  pub palette: PaletteChoice,
  /// The fonts of the interface and of the code.
  pub font: FontChoice,
  /// The family of code and terminals; empty follows the interface font.
  pub code_font: String,
  /// How solid the window is in the dark appearance, in percent; under 100 the desktop shows through.
  pub window_opacity: u32,
  /// The folder new and cloned projects go into; `None` is the folder of the open project, else home.
  pub projects_dir: Option<PathBuf>,
  /// The size of the code in the editor and in changes, in pixels, within [`FONT_SIZES`].
  pub code_font_size: u32,
  /// The size of file and folder names in Explorer, in pixels.
  pub explorer_font_size: u32,
  /// Write edited files to disk after a pause in typing.
  pub auto_save: bool,
  /// Reuse a temporary tab when files are opened with a single click.
  pub preview_editors: bool,
  /// Hide the overview of the file at the right edge of the editor.
  pub hide_minimap: bool,
  /// The one-time setup of the device pane (simulators and emulators) was completed.
  pub devices_ready: bool,
  /// The instructions the commit message generator follows besides its rules; `None` is the built-in text, `Some("")` none at all.
  pub commit_instructions: Option<String>,
  /// Ask GitHub for a newer release when the app starts.
  pub check_updates: bool,
  /// Offer the worktree manager (the Worktrees button of the branch menu and its palette command).
  pub worktrees: bool,
  /// The welcome dialog was shown once; it is not offered again unprompted.
  pub welcome_shown: bool,
  /// The language of the interface as a tag (`en`, `tr`); empty is English. A tag with no translation falls back to English.
  pub locale: String,
  /// How many lines of history each new terminal keeps, within [`TERMINAL_SCROLLBACK`].
  pub terminal_scrollback: u32,
  /// Refuse a commit whose subject does not follow Conventional Commits.
  pub conventional_commits: bool,
  /// The order of the activity bar's buttons and which of them are hidden.
  pub activity_bar: ActivityBarLayout,
  /// The width the user gave the left column, in pixels, the same in every view of the rail; `None` is the built-in width.
  pub sidebar_width: Option<u32>,
  /// The projects (their canonical folders) whose language servers the user approved: a server can run code from the project, so each
  /// project is approved once, and this list is how it is remembered.
  pub language_projects: Vec<PathBuf>,
  /// Names of inherited environment variables that agent sessions may keep although they look like credentials. Agent sessions start
  /// without the cloud tokens and keys of the app's environment; a name listed here is the user's opt-in for one of them.
  pub agent_environment: Vec<String>,
  /// Language families whose server the user turned on (`typescript`, `rust`…). A server is off until it is listed here.
  pub enabled_language_servers: Vec<String>,
  /// Language families whose server was offered once, when the first file of that language was opened; it is not offered again.
  pub offered_language_servers: Vec<String>,
  /// The program the user chose for a family's language server.
  pub language_server_programs: BTreeMap<String, PathBuf>,
  /// Have zsh and bash report where commands start and how they end.
  pub shell_integration: bool,
  /// Announce a long terminal command that finished while the user was elsewhere.
  pub command_finished_notice: bool,
  /// The palette commands the user starred, by their English title.
  pub favorite_commands: Vec<String>,
  /// Colors changed on top of the built-in appearances.
  pub theme_colors: crate::ThemeColors,
  /// The sidebar was hidden.
  pub sidebar_hidden: bool,
  /// Where the terminal panel was last shown.
  pub terminal_dock: TerminalDock,
  /// The experiments the user turned on; all are off by default.
  pub experiments: BTreeSet<Experiment>,
  /// The choices about coding agents, their accounts and their automations.
  pub agents: crate::AgentPreferences,
}

impl Default for Preferences {
  /// Supply the initial settings and fallback values for incomplete files.
  fn default() -> Self {
    Self {
      theme: ThemeChoice::default(),
      palette: PaletteChoice::default(),
      font: FontChoice::default(),
      code_font: String::new(),
      window_opacity: MAX_WINDOW_OPACITY,
      projects_dir: None,
      code_font_size: DEFAULT_CODE_FONT_SIZE,
      explorer_font_size: DEFAULT_EXPLORER_FONT_SIZE,
      auto_save: false,
      preview_editors: true,
      hide_minimap: false,
      devices_ready: false,
      commit_instructions: None,
      check_updates: true,
      worktrees: true,
      welcome_shown: false,
      locale: String::new(),
      terminal_scrollback: DEFAULT_TERMINAL_SCROLLBACK,
      conventional_commits: false,
      activity_bar: ActivityBarLayout::default(),
      sidebar_width: None,
      language_projects: Vec::new(),
      agent_environment: Vec::new(),
      enabled_language_servers: Vec::new(),
      offered_language_servers: Vec::new(),
      language_server_programs: BTreeMap::new(),
      shell_integration: true,
      command_finished_notice: true,
      favorite_commands: Vec::new(),
      theme_colors: Default::default(),
      sidebar_hidden: false,
      terminal_dock: TerminalDock::default(),
      experiments: BTreeSet::new(),
      agents: Default::default(),
    }
  }
}

impl Preferences {
  /// Whether the user turned an experiment on.
  pub fn experiment_enabled(&self, experiment: Experiment) -> bool {
    self.experiments.contains(&experiment)
  }

  /// Turn an experiment on or off.
  pub fn set_experiment(&mut self, experiment: Experiment, enabled: bool) {
    if enabled {
      self.experiments.insert(experiment);
    } else {
      self.experiments.remove(&experiment);
    }
  }

  /// Whether two sets of settings look the same: theme, colors, fonts and window opacity. These are shared by every profile.
  pub fn same_appearance(&self, other: &Preferences) -> bool {
    self.theme == other.theme
      && self.palette == other.palette
      && self.theme_colors == other.theme_colors
      && self.window_opacity == other.window_opacity
      && self.font == other.font
      && self.code_font == other.code_font
      && self.code_font_size == other.code_font_size
      && self.explorer_font_size == other.explorer_font_size
  }

  /// Takes over everything the Appearance settings hold from `other`, leaving the rest of these settings as they are.
  pub fn adopt_appearance(&mut self, other: &Preferences) {
    self.theme = other.theme;
    self.palette = other.palette;
    self.theme_colors = other.theme_colors.clone();
    self.window_opacity = other.window_opacity;
    self.font = other.font;
    self.code_font = other.code_font.clone();
    self.code_font_size = other.code_font_size;
    self.explorer_font_size = other.explorer_font_size;
  }

  /// Reads the settings; a missing or damaged file gives the defaults.
  pub fn load(path: &Path) -> Self {
    let Some(root) = crate::read_document(path, &crate::PREFERENCES) else {
      return Self::default();
    };
    Self {
      theme: root.get("theme").and_then(Value::as_str).map(ThemeChoice::from_name).unwrap_or_default(),
      palette: root.get("palette").and_then(Value::as_str).map(PaletteChoice::from_name).unwrap_or_default(),
      font: root.get("font").and_then(Value::as_str).map(FontChoice::from_name).unwrap_or_default(),
      code_font: root.get("code_font").and_then(Value::as_str).unwrap_or_default().to_string(),
      window_opacity: root
        .get("window_opacity")
        .and_then(Value::as_u64)
        .map_or(MAX_WINDOW_OPACITY, |percent| (percent as u32).clamp(MIN_WINDOW_OPACITY, MAX_WINDOW_OPACITY)),
      projects_dir: root.get("projects_dir").and_then(Value::as_str).map(PathBuf::from),
      code_font_size: font_size(root.get("code_font_size"), DEFAULT_CODE_FONT_SIZE),
      explorer_font_size: font_size(root.get("explorer_font_size"), DEFAULT_EXPLORER_FONT_SIZE),
      auto_save: root.get("auto_save").and_then(Value::as_bool).unwrap_or(false),
      preview_editors: root.get("preview_editors").and_then(Value::as_bool).unwrap_or(true),
      hide_minimap: root.get("hide_minimap").and_then(Value::as_bool).unwrap_or(false),
      devices_ready: root.get("devices_ready").and_then(Value::as_bool).unwrap_or(false),
      commit_instructions: root.get("commit_instructions").and_then(Value::as_str).map(str::to_owned),
      check_updates: root.get("check_updates").and_then(Value::as_bool).unwrap_or(true),
      worktrees: root.get("worktrees").and_then(Value::as_bool).unwrap_or(true),
      welcome_shown: root.get("welcome_shown").and_then(Value::as_bool).unwrap_or(false),
      locale: root.get("locale").and_then(Value::as_str).unwrap_or_default().to_owned(),
      terminal_scrollback: root
        .get("terminal_scrollback")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_TERMINAL_SCROLLBACK, |lines| lines.clamp(*TERMINAL_SCROLLBACK.start() as u64, *TERMINAL_SCROLLBACK.end() as u64) as u32),
      conventional_commits: root.get("conventional_commits").and_then(Value::as_bool).unwrap_or(false),
      activity_bar: ActivityBarLayout { order: strings(root.get("activity_order")), hidden: strings(root.get("activity_hidden")) },
      sidebar_width: root.get("sidebar_width").and_then(Value::as_u64).and_then(|width| u32::try_from(width).ok()),
      language_projects: strings(root.get("language_projects")).into_iter().map(PathBuf::from).collect(),
      agent_environment: strings(root.get("agent_environment")),
      shell_integration: root.get("shell_integration").and_then(Value::as_bool).unwrap_or(true),
      command_finished_notice: root.get("command_finished_notice").and_then(Value::as_bool).unwrap_or(true),
      theme_colors: crate::theme_colors::valid_colors(root.get("theme_colors")),
      sidebar_hidden: root.get("sidebar_hidden").and_then(Value::as_bool).unwrap_or(false),
      terminal_dock: root.get("terminal_dock").and_then(Value::as_str).map(TerminalDock::from_name).unwrap_or_default(),
      favorite_commands: strings(root.get("favorite_commands")),
      // Unknown names (an experiment that was removed) are ignored instead of failing the whole file.
      experiments: strings(root.get("experiments")).iter().filter_map(|id| Experiment::from_id(id)).collect(),
      enabled_language_servers: strings(root.get("enabled_language_servers")),
      offered_language_servers: strings(root.get("offered_language_servers")),
      agents: root.get("agents").and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default(),
      language_server_programs: root
        .get("language_server_programs")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(family, program)| Some((family.clone(), PathBuf::from(program.as_str()?))))
        .collect(),
    }
  }

  /// Persist the profile preferences through the atomic JSON writer.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = json!({
      "theme": self.theme.name(),
      "palette": self.palette.name(),
      "font": self.font.name(),
      "code_font": self.code_font,
      "window_opacity": self.window_opacity,
      "projects_dir": self.projects_dir.as_ref().map(|path| path.to_string_lossy()),
      "code_font_size": self.code_font_size,
      "explorer_font_size": self.explorer_font_size,
      "auto_save": self.auto_save,
      "preview_editors": self.preview_editors,
      "hide_minimap": self.hide_minimap,
      "devices_ready": self.devices_ready,
      "commit_instructions": self.commit_instructions,
      "check_updates": self.check_updates,
      "worktrees": self.worktrees,
      "welcome_shown": self.welcome_shown,
      "locale": self.locale,
      "conventional_commits": self.conventional_commits,
      "terminal_scrollback": self.terminal_scrollback,
      "activity_order": self.activity_bar.order,
      "activity_hidden": self.activity_bar.hidden,
      "sidebar_width": self.sidebar_width,
      "language_projects": self.language_projects.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
      "agent_environment": self.agent_environment,
      "shell_integration": self.shell_integration,
      "command_finished_notice": self.command_finished_notice,
      "favorite_commands": self.favorite_commands,
      "theme_colors": self.theme_colors,
      "sidebar_hidden": self.sidebar_hidden,
      "terminal_dock": self.terminal_dock.name(),
      "experiments": self.experiments.iter().map(|experiment| experiment.id()).collect::<Vec<_>>(),
      "agents": self.agents,
      "enabled_language_servers": self.enabled_language_servers,
      "offered_language_servers": self.offered_language_servers,
      "language_server_programs": self
        .language_server_programs
        .iter()
        .map(|(family, program)| (family.clone(), Value::from(program.to_string_lossy().into_owned())))
        .collect::<serde_json::Map<_, _>>(),
    });
    crate::write_document(path, &crate::PREFERENCES, value)
  }
}

/// Clamp a stored size to the editor's supported range and fall back when missing.
fn font_size(value: Option<&Value>, default: u32) -> u32 {
  value.and_then(Value::as_u64).map_or(default, |size| size.clamp(*FONT_SIZES.start() as u64, *FONT_SIZES.end() as u64) as u32)
}

/// The strings of a JSON array; anything else gives none.
fn strings(value: Option<&Value>) -> Vec<String> {
  value.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}
