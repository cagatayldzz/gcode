//! How a panel talks to the app: the events it receives, the effects it asks for, and what the app lends it.

use crate::View;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// The service that hosts a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
  GitHub,
  GitLab,
  AzureDevOps,
}

/// The open project's repository on a service for which the user connected an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
  pub provider: Provider,
  pub owner: String,
  pub name: String,
  /// The address the project's remote has.
  pub url: String,
  /// What the service's API paths for this repository start with; [`Host::request`] accepts only paths that continue it.
  pub path: String,
}

/// A project board of the repository's service (GitHub Projects).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
  pub number: u64,
  pub title: String,
  pub url: String,
  pub closed: bool,
  pub description: String,
  /// The issue's status on the board, when the list is about an issue and the board has one.
  pub status: String,
}

/// What the account may not change in the open project's repository: why, when the app knows that the service would refuse it, and
/// `None` when it is allowed or cannot be told beforehand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteRefusals {
  /// Creating and changing issues (work items on Azure DevOps).
  pub issues: Option<String>,
  /// Changing pull requests.
  pub pulls: Option<String>,
}

/// What an extension may ask the app to do for the open project. A project the user did not trust is denied every capability that
/// reaches outside the extension's own data, and the extension is told how to ask for trust instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
  /// A request to the project's repository host with the account the user connected ([`Host::request`]).
  Network,
  /// Starting a process for the project.
  Process,
  /// Reading the project's files.
  ProjectFiles,
  /// Keeping the extension's own document and attachments, in the app's data folder and not in the project.
  OwnData,
}

impl Capability {
  /// Whether the capability needs the project to be trusted: everything but the extension's own data.
  pub fn needs_trust(self) -> bool {
    !matches!(self, Capability::OwnData)
  }
}

/// What an extension tells the user when the project is not trusted and it was refused a capability.
pub const NOT_TRUSTED: &str = "Trust this project to let extensions use its repository account. Until then they only keep their own data.";

/// What the app lends a panel, answering for the open project.
pub trait Host: Send + Sync {
  /// Whether the extension may use `capability` for the open project. The app denies those that need trust (see
  /// [`Capability::needs_trust`]) in a project the user has not trusted.
  fn allows(&self, _capability: Capability) -> bool {
    true
  }

  /// The open project's folder, for a panel that may read its files ([`Capability::ProjectFiles`]); `None` otherwise.
  fn project_folder(&self) -> Option<std::path::PathBuf> {
    None
  }

  /// The open project's repository, or `None` when no connected account serves it.
  fn repository(&self) -> Option<Repository>;

  /// The name of the connected account that serves the open project, so a panel can tell which things are the user's own. Since
  /// contract 1.2.
  fn login(&self) -> Option<String> {
    None
  }

  /// A request to the open project's repository on its service, signed in with the account the user connected. `path` must continue
  /// [`Repository::path`]; the host refuses any other. The panel never sees the token.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String>;

  /// Whether the last request failed because the account's token was refused or lacks a permission, so the panel can offer the
  /// account settings without reading the text of the failure.
  fn credential_refused(&self) -> bool {
    false
  }

  /// What the account's token is known not to allow, so a panel can say so before an action is tried. It may ask the service, so
  /// it is called off the interface thread like a request. Since contract 1.5.
  fn write_refusals(&self) -> WriteRefusals {
    WriteRefusals::default()
  }

  /// The project boards linked to the open project's repository, or with `issue` the boards that issue is on. Since contract 1.1.
  fn boards(&self, _issue: Option<u64>) -> Result<Vec<Board>, String> {
    Err("Project boards are not available here.".into())
  }

  /// The document the extension saved for the open project, or `None` when it saved nothing yet.
  fn load_data(&self) -> Result<Option<Value>, String> {
    Err("This extension cannot keep data here.".into())
  }

  /// Replaces the document the extension keeps for the open project.
  fn save_data(&self, _: Value) -> Result<(), String> {
    Err("This extension cannot keep data here.".into())
  }

  /// Changes that document as one step: `change` is given what is saved now and returns what to save, or `None` to leave it.
  /// Nothing else writes the document in between, which a [`Host::load_data`] followed by a [`Host::save_data`] does not
  /// promise: a paired phone may write too. Since contract 1.6.
  fn update_data(&self, change: &mut dyn FnMut(Option<Value>) -> Result<Option<Value>, String>) -> Result<(), String> {
    match change(self.load_data()?)? {
      Some(value) => self.save_data(value),
      None => Ok(()),
    }
  }

  /// Keeps an image for the open project and returns the plain file name it was stored under, which Markdown refers to as
  /// `attachment:NAME`. The same bytes always give the same name.
  fn save_attachment(&self, _: &[u8]) -> Result<String, String> {
    Err("This extension cannot keep files here.".into())
  }
}

/// Something that happened in the view of a panel. New events come with new minor versions of the contract, so a panel ignores
/// the ones it does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
  /// The view is shown, or another project is open: read what the panel shows.
  Init,
  /// Time passed, or the window came to the front: a panel that shows data of a service reads it again quietly, keeping what the user
  /// has chosen or typed; the others ignore it.
  Refresh,
  /// A button was pressed.
  Click(String),
  /// A row of a list was chosen.
  Select(String),
  /// Another choice of a row of tabs was made.
  Tab { id: String, value: String },
  /// The text of a live field changed.
  Input { id: String, value: String },
  /// An action of the context menu of a row was confirmed.
  Menu { item: String, action: String },
  /// An image was pasted into a field that takes attachments, or chosen after [`Effect::PickImage`].
  Attach(Vec<u8>),
  /// A file was chosen after [`Effect::PickFile`].
  File { id: String, path: std::path::PathBuf },
  /// Slow work a panel split off from an earlier event with [`Effect::Queue`], so that the view could draw first.
  Load,
}

/// The text in each field of the view, by the id of the field, at the time of an event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields(pub HashMap<String, String>);

impl Fields {
  /// The text in the field `id`; empty when the view has no such field.
  pub fn get(&self, id: &str) -> &str {
    self.0.get(id).map_or("", String::as_str)
  }
}

/// Something a panel asks the app to do, once the call that returned it has ended.
#[derive(Clone)]
pub enum Effect {
  /// Shows a short message.
  Notify(String),
  /// Shows a message about something that failed.
  Error(String),
  /// Puts this text on the clipboard. Since contract 1.2.
  Copy(String),
  /// Opens an `https` address in the browser.
  OpenUrl(String),
  /// Asks the user for an image file; the app answers with [`Event::Attach`] when one is chosen.
  PickImage,
  /// Asks the user for a file; the app answers with [`Event::File`] under the same id when one is chosen.
  PickFile { id: String, prompt: String },
  /// Opens the box of a new conversation in the open project with this text in it. Nothing is sent: the user reads it first.
  Compose(String),
  /// Asks the user to trust the open project, which is what lifts the denial of a [`Capability`].
  AskTrust,
  /// Opens Settings on the Accounts page, where the user connects an account or gives its token more permissions.
  OpenAccounts,
  /// Opens a dialog that runs a long job the user has to agree to and may follow.
  Task(Arc<dyn Task>),
  /// Sends the panel this event once the view it just returned is drawn: slow work (a request) is split off the event that caused it,
  /// so that the interface answers at once and shows a placeholder meanwhile.
  Queue(Event),
  /// Asks the app to show the screen of an iOS simulator in its own window area, where the device can be looked at and controlled.
  ShowDevice { id: String, name: String, detail: String },
}

/// A long job with its own dialog, such as installing a toolchain. The app asks the user to continue, runs it off the interface thread
/// and shows what it reports; the panel is told to read again when the job has ended.
pub trait Task: Send + Sync {
  /// The title of the dialog.
  fn title(&self) -> String;

  /// What the job does, shown before the user agrees to it.
  fn intro(&self) -> String;

  /// A page the user may read before agreeing: its label and address.
  fn terms(&self) -> Option<(String, String)> {
    None
  }

  /// The steps of the job in order, each a name and what it does; empty for a job that is not shown in steps.
  fn steps(&self) -> Vec<(String, String)> {
    Vec::new()
  }

  /// Does the work. Returns the message to show when it failed.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String>;
}

/// What a running [`Task`] can tell the user and ask of them.
pub trait TaskIo {
  /// Adds a line to the details of the job.
  fn log(&mut self, line: &str);

  /// Says which of [`Task::steps`] the job has reached, counted from 0; the steps before it are done.
  fn step(&mut self, _index: usize) {}

  /// Reports how far the job is (`None` while that is not known) and what it is doing.
  fn progress(&mut self, percent: Option<f32>, step: &str);

  /// Shows `text` and asks whether to go on; blocks until the user answers. `false` means the user declined or cancelled.
  fn review(&mut self, prompt: &str, text: &str) -> bool;

  /// Whether the user cancelled the job; a job that notices this stops what it runs and returns.
  fn cancelled(&self) -> bool;
}

/// The code of an extension's view: it keeps its own state, reacts to events and says what to show. The app runs it on a background
/// thread, one event at a time, and draws the [`View`] it returns with its own components, so every extension looks like the app.
pub trait Panel: Send {
  /// Handles an event. `fields` holds the text of the fields of the view; the panel reaches the service and its saved data only
  /// through `host`.
  fn update(&mut self, event: &Event, fields: &Fields, host: &dyn Host) -> Vec<Effect>;

  /// What to show now: the sidebar, and a page for the main area when there is one.
  fn view(&self) -> View;

  /// The number on the extension's activity button (nothing when `None` or 0).
  fn badge(&self) -> Option<usize> {
    None
  }

  /// How often the app sends [`Event::Refresh`] while the view is the one shown in the front window, for a panel whose data changes on
  /// its own within seconds; `None` for the ordinary, much slower refresh. It is asked after every event. Since contract 1.7.
  fn refresh_every(&self) -> Option<std::time::Duration> {
    None
  }

  /// A short text to show on the row that `event` concerns while the panel works on it, such as "Starting…". An empty text shows only
  /// a small spinner on the row, and leaves the row's own words as they are.
  fn pending(&self, _event: &Event) -> Option<&'static str> {
    None
  }

  /// The id of the row `event` concerns, which shows the spinner while the work runs. By default the row that was chosen, or the one
  /// whose menu action was confirmed.
  fn pending_row(&self, event: &Event) -> Option<String> {
    match event {
      Event::Select(id) | Event::Menu { item: id, .. } => Some(id.clone()),
      _ => None,
    }
  }
}
