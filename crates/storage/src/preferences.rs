//! Defines profile preferences and the defaults used when stored values are missing or invalid.

use crate::DeletedAutomation;
use serde_json::{json, Map, Value};
use std::{
  collections::BTreeMap,
  io,
  path::{Path, PathBuf},
};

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
  /// Black and white with blue links, after Vercel.
  Vercel,
  /// Warm grays with the Azure blue, after Azure DevOps.
  AzureDevOps,
  /// Violet-tinted grays with a purple accent, after GitLab.
  GitLab,
}

impl PaletteChoice {
  /// Encode the palette as its persisted setting name.
  fn name(self) -> &'static str {
    match self {
      Self::GitHub => "github",
      Self::Carbon => "carbon",
      Self::Own => "own",
      Self::Vercel => "vercel",
      Self::AzureDevOps => "azure-devops",
      Self::GitLab => "gitlab",
    }
  }

  /// Decode a palette setting and use the default for unknown values.
  fn from_name(name: &str) -> Self {
    match name {
      "carbon" => Self::Carbon,
      "own" => Self::Own,
      "vercel" => Self::Vercel,
      "azure-devops" => Self::AzureDevOps,
      "gitlab" => Self::GitLab,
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

/// When the computer is kept from going to sleep by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeepAwake {
  /// The system sleeps as it is set to.
  #[default]
  Off,
  /// While an assistant is working or paired phones can connect.
  Agent,
  /// The whole time the app is open.
  On,
}

impl KeepAwake {
  /// The name the choice is saved under.
  pub fn name(self) -> &'static str {
    match self {
      Self::Off => "off",
      Self::Agent => "agent",
      Self::On => "on",
    }
  }

  /// The choice saved under `name`; an unknown one leaves the system alone.
  pub fn from_name(name: &str) -> Self {
    match name {
      "agent" => Self::Agent,
      "on" => Self::On,
      _ => Self::Off,
    }
  }

  /// Whether the computer is to stay awake now, `working` saying that an assistant is at work and `reachable` that paired phones
  /// can connect.
  pub fn holds(self, working: bool, reachable: bool) -> bool {
    match self {
      Self::Off => false,
      // A sleeping computer answers no phone, so mobile access counts like work.
      Self::Agent => working || reachable,
      Self::On => true,
    }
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
  /// Whether a see-through window dims what is bright behind it, so that a white page does not wash it out.
  pub window_auto_dim: bool,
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
  /// The one-time setup of the device pane (simulators and emulators) was completed.
  pub devices_ready: bool,
  /// The instructions the commit message generator follows besides its rules; `None` is the built-in text, `Some("")` none at all.
  pub commit_instructions: Option<String>,
  /// Commit what a conversation changed to its own branch whenever a turn ends.
  pub branch_after_turn: bool,
  /// Push that commit, open its pull request and merge it without asking. Needs `branch_after_turn`.
  pub merge_after_turn: bool,
  /// Comment on a conversation's issue with the commit that closed it. The issue is closed either way.
  pub comment_on_issues: bool,
  /// After the default branch is pushed, the assistant of a conversation is asked whether its issue is resolved there.
  pub verify_issues: bool,
  /// Ask GitHub for a newer release when the app starts.
  pub check_updates: bool,
  /// Ask each assistant's program for its account's limits by itself. It asks no model. A file from before this setting follows
  /// `check_updates`, which used to decide both.
  pub check_usage: bool,
  /// The welcome dialog was shown once; it is not offered again unprompted.
  pub welcome_shown: bool,
  /// The language of the interface as a tag (`en`, `tr`); empty is English. A tag with no translation falls back to English.
  pub locale: String,
  /// How many lines of history each new terminal keeps, within [`TERMINAL_SCROLLBACK`].
  pub terminal_scrollback: u32,
  /// Refuse a commit whose subject does not follow Conventional Commits.
  pub conventional_commits: bool,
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
  /// The experimental log of repository changes and finished conversations, with its button in the title bar.
  pub notification_center: bool,
  /// Leave the steps of a finished turn unfolded instead of closing them under one line.
  pub expand_tool_steps: bool,
  /// Ask the assistant for a title of each new conversation. It is a model request of its own on the user's account, so it is off
  /// until asked for; without it the first line of the message names the conversation.
  pub assistant_titles: bool,
  /// Give every conversation the app's own tools: the built-in browser and opening other conversations. Their definitions are
  /// part of what the model reads with each request, so a conversation costs what it does in the program alone until asked for.
  pub app_tools: bool,
  /// The most tokens one message, one conversation and one workflow may reach before the app asks; 0 is no limit.
  pub cap_turn: u64,
  pub cap_thread: u64,
  pub cap_workflow: u64,
  /// Ask before quitting while an assistant is working.
  pub confirm_quit: bool,
  /// When the computer is kept from going to sleep by itself.
  pub keep_awake: KeepAwake,
  /// Keep the commands of terminals running while the app is closed, where the session host is available.
  pub persistent_terminals: bool,
  /// The palette commands the user starred, by their English title.
  pub favorite_commands: Vec<String>,
  /// Colors changed on top of the built-in appearances.
  pub theme_colors: crate::ThemeColors,
  /// The sidebar was hidden.
  pub sidebar_hidden: bool,
  /// Where the terminal panel was last shown.
  pub terminal_dock: TerminalDock,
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
      window_auto_dim: true,
      projects_dir: None,
      code_font_size: DEFAULT_CODE_FONT_SIZE,
      explorer_font_size: DEFAULT_EXPLORER_FONT_SIZE,
      auto_save: false,
      preview_editors: true,
      devices_ready: false,
      commit_instructions: None,
      branch_after_turn: false,
      merge_after_turn: false,
      comment_on_issues: true,
      verify_issues: true,
      check_updates: true,
      check_usage: true,
      welcome_shown: false,
      locale: String::new(),
      terminal_scrollback: DEFAULT_TERMINAL_SCROLLBACK,
      conventional_commits: false,
      sidebar_width: None,
      language_projects: Vec::new(),
      agent_environment: Vec::new(),
      enabled_language_servers: Vec::new(),
      offered_language_servers: Vec::new(),
      language_server_programs: BTreeMap::new(),
      shell_integration: true,
      command_finished_notice: true,
      notification_center: false,
      expand_tool_steps: false,
      assistant_titles: false,
      app_tools: false,
      cap_turn: 0,
      cap_thread: 0,
      cap_workflow: 0,
      confirm_quit: true,
      keep_awake: KeepAwake::default(),
      persistent_terminals: true,
      favorite_commands: Vec::new(),
      theme_colors: Default::default(),
      sidebar_hidden: false,
      terminal_dock: TerminalDock::default(),
      agents: Default::default(),
    }
  }
}

impl Preferences {
  /// Whether two sets of settings look the same: theme, colors, fonts and window opacity. These are shared by every profile.
  pub fn same_appearance(&self, other: &Preferences) -> bool {
    self.theme == other.theme
      && self.palette == other.palette
      && self.theme_colors == other.theme_colors
      && self.window_opacity == other.window_opacity
      && self.window_auto_dim == other.window_auto_dim
      && self.font == other.font
      && self.code_font == other.code_font
      && self.code_font_size == other.code_font_size
      && self.explorer_font_size == other.explorer_font_size
      && self.locale == other.locale
  }

  /// Takes over everything the Appearance settings hold from `other`, leaving the rest of these settings as they are.
  pub fn adopt_appearance(&mut self, other: &Preferences) {
    self.theme = other.theme;
    self.palette = other.palette;
    self.theme_colors = other.theme_colors.clone();
    self.window_opacity = other.window_opacity;
    self.window_auto_dim = other.window_auto_dim;
    self.font = other.font;
    self.code_font = other.code_font.clone();
    self.code_font_size = other.code_font_size;
    self.explorer_font_size = other.explorer_font_size;
    // One process shows one language, so it is the same in every profile.
    self.locale.clone_from(&other.locale);
  }

  /// Reads the settings; a missing or damaged file gives the defaults.
  pub fn load(path: &Path) -> Self {
    Self::read(path).unwrap_or_default()
  }

  /// The settings saved at `path`, or `None` when there is no file that can be read.
  pub(crate) fn read(path: &Path) -> Option<Self> {
    crate::read_document(path, &crate::PREFERENCES).map(|root| Self::from_document(&root))
  }

  /// The settings a saved document holds; what it lacks has its default.
  pub(crate) fn from_document(root: &Map<String, Value>) -> Self {
    let mut preferences = Self {
      theme: root.get("theme").and_then(Value::as_str).map(ThemeChoice::from_name).unwrap_or_default(),
      palette: root.get("palette").and_then(Value::as_str).map(PaletteChoice::from_name).unwrap_or_default(),
      font: root.get("font").and_then(Value::as_str).map(FontChoice::from_name).unwrap_or_default(),
      code_font: root.get("code_font").and_then(Value::as_str).unwrap_or_default().to_string(),
      // On unless it was switched off, also for settings saved before it existed.
      window_auto_dim: root.get("window_auto_dim").and_then(|value| value.as_bool()).unwrap_or(true),
      window_opacity: root
        .get("window_opacity")
        .and_then(Value::as_u64)
        .map_or(MAX_WINDOW_OPACITY, |percent| (percent as u32).clamp(MIN_WINDOW_OPACITY, MAX_WINDOW_OPACITY)),
      projects_dir: root.get("projects_dir").and_then(Value::as_str).map(PathBuf::from),
      code_font_size: font_size(root.get("code_font_size"), DEFAULT_CODE_FONT_SIZE),
      explorer_font_size: font_size(root.get("explorer_font_size"), DEFAULT_EXPLORER_FONT_SIZE),
      auto_save: root.get("auto_save").and_then(Value::as_bool).unwrap_or(false),
      preview_editors: root.get("preview_editors").and_then(Value::as_bool).unwrap_or(true),
      devices_ready: root.get("devices_ready").and_then(Value::as_bool).unwrap_or(false),
      commit_instructions: root.get("commit_instructions").and_then(Value::as_str).map(str::to_owned),
      branch_after_turn: root.get("branch_after_turn").and_then(Value::as_bool).unwrap_or(false),
      merge_after_turn: root.get("merge_after_turn").and_then(Value::as_bool).unwrap_or(false),
      comment_on_issues: root.get("comment_on_issues").and_then(Value::as_bool).unwrap_or(true),
      verify_issues: root.get("verify_issues").and_then(Value::as_bool).unwrap_or(true),
      check_updates: root.get("check_updates").and_then(Value::as_bool).unwrap_or(true),
      // One switch covered both before, so who turned it off keeps both off.
      check_usage: root.get("check_usage").or_else(|| root.get("check_updates")).and_then(Value::as_bool).unwrap_or(true),
      welcome_shown: root.get("welcome_shown").and_then(Value::as_bool).unwrap_or(false),
      locale: root.get("locale").and_then(Value::as_str).unwrap_or_default().to_owned(),
      terminal_scrollback: root
        .get("terminal_scrollback")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_TERMINAL_SCROLLBACK, |lines| lines.clamp(*TERMINAL_SCROLLBACK.start() as u64, *TERMINAL_SCROLLBACK.end() as u64) as u32),
      conventional_commits: root.get("conventional_commits").and_then(Value::as_bool).unwrap_or(false),
      sidebar_width: root.get("sidebar_width").and_then(Value::as_u64).and_then(|width| u32::try_from(width).ok()),
      language_projects: strings(root.get("language_projects")).into_iter().map(PathBuf::from).collect(),
      agent_environment: strings(root.get("agent_environment")),
      shell_integration: root.get("shell_integration").and_then(Value::as_bool).unwrap_or(true),
      command_finished_notice: root.get("command_finished_notice").and_then(Value::as_bool).unwrap_or(true),
      notification_center: root.get("notification_center").and_then(Value::as_bool).unwrap_or(false),
      expand_tool_steps: root.get("expand_tool_steps").and_then(Value::as_bool).unwrap_or(false),
      assistant_titles: root.get("assistant_titles").and_then(Value::as_bool).unwrap_or(false),
      app_tools: root.get("app_tools").and_then(Value::as_bool).unwrap_or(false),
      cap_turn: root.get("cap_turn").and_then(Value::as_u64).unwrap_or(0),
      cap_thread: root.get("cap_thread").and_then(Value::as_u64).unwrap_or(0),
      cap_workflow: root.get("cap_workflow").and_then(Value::as_u64).unwrap_or(0),
      confirm_quit: root.get("confirm_quit").and_then(Value::as_bool).unwrap_or(true),
      keep_awake: root.get("keep_awake").and_then(Value::as_str).map(KeepAwake::from_name).unwrap_or_default(),
      persistent_terminals: root.get("persistent_terminals").and_then(Value::as_bool).unwrap_or(true),
      theme_colors: crate::theme_colors::valid_colors(root.get("theme_colors")),
      sidebar_hidden: root.get("sidebar_hidden").and_then(Value::as_bool).unwrap_or(false),
      terminal_dock: root.get("terminal_dock").and_then(Value::as_str).map(TerminalDock::from_name).unwrap_or_default(),
      favorite_commands: strings(root.get("favorite_commands")),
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
    };
    // An older build writes a deleted automation back but keeps the record of its deletion, which is applied here.
    preferences.agents.merge_deleted(&[]);
    preferences
  }

  /// Takes over the deletions saved at `path`, so that settings held since before one was made do not bring the automation back.
  pub fn adopt_deleted_automations(&mut self, path: &Path) {
    let saved = crate::read_document(path, &crate::PREFERENCES)
      .and_then(|root| serde_json::from_value::<Vec<DeletedAutomation>>(root.get("agents")?.get("deleted_automations")?.clone()).ok());
    self.agents.merge_deleted(&saved.unwrap_or_default());
  }

  /// Persist the profile preferences through the atomic JSON writer.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    // Another copy of the app may have deleted an automation since these settings were read.
    let mut current = self.clone();
    current.adopt_deleted_automations(path);
    crate::write_document(path, &crate::PREFERENCES, current.document())
  }

  /// The settings as they are written to the file.
  pub(crate) fn document(&self) -> Value {
    json!({
      "theme": self.theme.name(),
      "palette": self.palette.name(),
      "font": self.font.name(),
      "code_font": self.code_font,
      "window_opacity": self.window_opacity,
      "window_auto_dim": self.window_auto_dim,
      "projects_dir": self.projects_dir.as_ref().map(|path| path.to_string_lossy()),
      "code_font_size": self.code_font_size,
      "explorer_font_size": self.explorer_font_size,
      "auto_save": self.auto_save,
      "preview_editors": self.preview_editors,
      "devices_ready": self.devices_ready,
      "commit_instructions": self.commit_instructions,
      "branch_after_turn": self.branch_after_turn,
      "merge_after_turn": self.merge_after_turn,
      "comment_on_issues": self.comment_on_issues,
      "verify_issues": self.verify_issues,
      "check_updates": self.check_updates,
      "check_usage": self.check_usage,
      "welcome_shown": self.welcome_shown,
      "locale": self.locale,
      "conventional_commits": self.conventional_commits,
      "terminal_scrollback": self.terminal_scrollback,
      "sidebar_width": self.sidebar_width,
      "language_projects": self.language_projects.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
      "agent_environment": self.agent_environment,
      "shell_integration": self.shell_integration,
      "command_finished_notice": self.command_finished_notice,
      "notification_center": self.notification_center,
      "expand_tool_steps": self.expand_tool_steps,
      "assistant_titles": self.assistant_titles,
      "app_tools": self.app_tools,
      "cap_turn": self.cap_turn,
      "cap_thread": self.cap_thread,
      "cap_workflow": self.cap_workflow,
      "confirm_quit": self.confirm_quit,
      "keep_awake": self.keep_awake.name(),
      "persistent_terminals": self.persistent_terminals,
      "favorite_commands": self.favorite_commands,
      "theme_colors": self.theme_colors,
      "sidebar_hidden": self.sidebar_hidden,
      "terminal_dock": self.terminal_dock.name(),
      "agents": self.agents,
      "enabled_language_servers": self.enabled_language_servers,
      "offered_language_servers": self.offered_language_servers,
      "language_server_programs": self
        .language_server_programs
        .iter()
        .map(|(family, program)| (family.clone(), Value::from(program.to_string_lossy().into_owned())))
        .collect::<serde_json::Map<_, _>>(),
    })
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
