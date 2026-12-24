//! Newer versions of the assistant programs: they are looked for now and then, offered on a card under the list of sessions (on
//! the rail where that list is not shown), and installed with the program's own update command.

use crate::strings::{tr, trf, trn};
use crate::{
  assistants::{assistants, Assistant},
  settings::SettingsModel,
};
use gpui_kit::{
  component::{notification::Notification, WindowExt as _},
  *,
};
use std::{
  collections::{HashMap, HashSet},
  time::Duration,
};
use ws_conversation::Start;
use ws_storage::Preferences;

/// How long after a check the next one is made.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The longest an update may take; a download is part of it.
const UPDATE_LIMIT: Duration = Duration::from_secs(600);

/// Set by the application: tests and other hosts of the interface never ask the network or run the programs.
struct Enabled;

impl Global for Enabled {}

/// An assistant program with a newer version published.
pub(crate) struct ToolUpdate {
  pub id: String,
  pub name: String,
  pub icon: Option<String>,
  /// The version on this computer.
  pub installed: String,
  /// The newest published version.
  pub version: String,
  /// The command that installs it, as the user is shown it.
  pub command: String,
  pub state: UpdateProgress,
}

/// How far the installation of one newer version got.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateProgress {
  Pending,
  Updating,
  /// Kept in the list so the card can say that it worked.
  Updated,
}

/// What is known about the programs, shared by the windows of a profile.
#[derive(Default)]
pub(crate) struct ToolState {
  pub available: Vec<ToolUpdate>,
  /// How often each program was updated while the app ran: a conversation started before an update starts its program anew.
  pub installed: HashMap<String, u64>,
  /// The offers the user closed, as agent id and version; they return at the next start or with a newer version.
  dismissed: HashSet<(String, String)>,
  watch: Option<Task<()>>,
}

impl ToolState {
  /// The offers to show: neither closed for now nor skipped for good.
  pub fn shown<'a>(&'a self, preferences: &'a Preferences) -> impl Iterator<Item = &'a ToolUpdate> {
    self.available.iter().filter(|tool| {
      !self.dismissed.contains(&(tool.id.clone(), tool.version.clone())) && preferences.agents.skipped_updates.get(&tool.id) != Some(&tool.version)
    })
  }
}

/// The line under the card's title, from how many offers are being installed, are installed and are listed.
pub fn update_summary(updating: usize, updated: usize, listed: usize) -> String {
  if updating > 0 {
    trf("toolUpdatesUpdatingOf", &[&(updated + 1), &(updated + updating)])
  } else if updated == listed {
    tr("toolUpdatesAllUpdated").to_string()
  } else {
    let waiting = listed - updated;
    trn(waiting, "toolUpdatesUpdateAvailable", "toolUpdatesUpdatesAvailable")
  }
}

/// Lets the windows look for newer versions of the assistant programs.
pub fn enable_tool_updates(cx: &mut App) {
  cx.set_global(Enabled);
}

/// The first run of digits and dots in what a program says of its version.
pub(crate) fn version_in(said: &str) -> Option<&str> {
  said
    .split_whitespace()
    .map(|word| word.trim_start_matches('v'))
    .find(|word| word.contains('.') && word.chars().all(|letter| letter.is_ascii_digit() || letter == '.'))
}

/// Runs the program through the login shell, which knows where it is installed, and gives what it printed.
fn run(program: &str, arguments: &[String], limit: Duration) -> Result<String, String> {
  let (shell, words) = Start::login_shell(program, arguments);
  let invocation = ws_process::Invocation::new(&shell).args(words.iter().map(String::as_str)).timeout(limit);
  let output = ws_process::run(&invocation, None).map_err(|failure| failure.detail().to_string())?;
  if output.success {
    Ok(output.stdout)
  } else {
    Err(format!("{}{}", output.stdout, output.stderr).trim().chars().take(400).collect())
  }
}

/// The newer version of an assistant's program; `None` when it is current, not installed or the answer cannot be had.
fn newer(assistant: &Assistant) -> Option<ToolUpdate> {
  let source = assistant.update.as_ref()?;
  let said = run(&assistant.program, &["--version".to_string()], Duration::from_secs(30)).ok()?;
  let installed = version_in(&said)?;
  let published = ws_updater::published_version(&source.latest).ok()?;
  ws_version::is_newer(&published, installed).then(|| ToolUpdate {
    id: assistant.id.clone(),
    name: assistant.name.clone(),
    icon: assistant.icon.clone(),
    installed: installed.to_string(),
    version: published,
    command: std::iter::once(assistant.program.as_str()).chain(source.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" "),
    state: UpdateProgress::Pending,
  })
}

impl SettingsModel {
  /// Looks for newer programs now and again every few hours, if the application asked for that.
  pub(crate) fn watch_tools(&mut self, cx: &mut Context<Self>) {
    if !cx.has_global::<Enabled>() {
      return;
    }
    self.tools.watch = Some(cx.spawn(async move |this, cx| loop {
      let found = cx.background_spawn(async { assistants().iter().filter_map(newer).collect::<Vec<_>>() }).await;
      let alive = this.update(cx, |this, cx| {
        // An update under way keeps its row.
        if !this.tools.available.iter().any(|tool| tool.state == UpdateProgress::Updating) {
          this.tools.available = found;
          cx.notify();
        }
      });
      if alive.is_err() {
        break;
      }
      cx.background_executor().timer(CHECK_EVERY).await;
    }));
  }

  /// Closes the card: the offers on it are not shown again until the app restarts or a newer version appears.
  pub(crate) fn dismiss_tool_updates(&mut self, cx: &mut Context<Self>) {
    let closed: Vec<_> = self.tools.shown(&self.preferences).map(|tool| (tool.id.clone(), tool.version.clone())).collect();
    self.tools.dismissed.extend(closed);
    cx.notify();
  }

  /// Never offers the waiting versions again; the choice is saved with the preferences.
  pub(crate) fn skip_tool_versions(&mut self, cx: &mut Context<Self>) {
    let skipped: Vec<_> = self
      .tools
      .shown(&self.preferences)
      .filter(|tool| tool.state == UpdateProgress::Pending)
      .map(|tool| (tool.id.clone(), tool.version.clone()))
      .collect();
    self.preferences.agents.skipped_updates.extend(skipped);
    cx.notify();
  }

  /// Installs every version that is waiting on the card; each program updates on its own.
  pub(crate) fn update_all_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let waiting: Vec<String> =
      self.tools.shown(&self.preferences).filter(|tool| tool.state == UpdateProgress::Pending).map(|tool| tool.id.clone()).collect();
    for id in waiting {
      self.update_tool(&id, false, window, cx);
    }
  }

  /// Installs the newer version with the program's own command, then has the conversations and the list of models use it.
  /// `announce` adds a notification on success, for the rail, which has no row that could say it.
  pub(crate) fn update_tool(&mut self, id: &str, announce: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(assistant) = assistants().into_iter().find(|assistant| assistant.id == id) else { return };
    let Some(source) = assistant.update.clone() else { return };
    let Some(tool) = self.tools.available.iter_mut().find(|tool| tool.id == id && tool.state == UpdateProgress::Pending) else { return };
    tool.state = UpdateProgress::Updating;
    cx.notify();
    let program = assistant.program.clone();
    let work = cx.background_spawn(async move { run(&program, &source.args, UPDATE_LIMIT) });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        let succeeded = result.is_ok();
        if let Some(tool) = this.tools.available.iter_mut().find(|tool| tool.id == assistant.id) {
          tool.state = if succeeded { UpdateProgress::Updated } else { UpdateProgress::Pending };
        }
        match result {
          Ok(_) => {
            *this.tools.installed.entry(assistant.id.clone()).or_default() += 1;
            crate::model_discovery::refresh(&this.preferences.agents, cx);
            if announce {
              window.push_notification(Notification::success(trf("toolUpdatesWasUpdatedNewMessagesUseThe", &[&assistant.name])), cx);
            }
          }
          Err(error) => {
            window.push_notification(crate::failure(trf("toolUpdatesCouldNotBeUpdatedError", &[&assistant.name, &error])), cx);
          }
        }
        cx.notify();
      });
    })
    .detach();
  }
}
