//! The views of extensions that have a panel. The panel (see `ws-extensions`) keeps a state, reacts to events and returns what to show as
//! plain elements; this file runs it off the interface thread and draws those elements with the app's own components, in the sidebar
//! and the main area. A panel never touches the interface, so an extension that is switched off simply has no view any more.

use crate::components::KeyboardStop as _;
use crate::components::{SpinButton, REFRESH_ICON};
use crate::menu::{Menu, MenuButton as _, MenuOnRightClick as _};
use crate::strings::{tr, trf};
use crate::{
  components::{icon_tile, section_heading, soft_input, soft_textarea, CenteredModal as _},
  task_dialog::TaskDialog,
  theme::{colors, row_divider, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    avatar::Avatar,
    button::{Button, ButtonVariant, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    notification::Notification,
    progress::Progress,
    scroll::ScrollableElement as _,
    skeleton::Skeleton,
    spinner::Spinner,
    tab::{Tab, TabBar},
    text::{TextView, TextViewStyle},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use serde_json::Value;
use std::time::Duration;
use std::{
  collections::{HashMap, HashSet, VecDeque},
  path::PathBuf,
  sync::{Arc, Mutex},
};
use ws_extensions::{
  Board, ButtonStyle, Capability, Confirm, Effect, Entry, Event, Fields, Gap, Host, ItemAction, MenuEntry, Moment, Node, Panel, PanelSpec, Post,
  Provider, Repository, TextStyle, Tone, View, WriteRefusals, NOT_TRUSTED,
};
use ws_hosting::{Accounts, RepoRef};

/// What the host of a panel knows: the open project, its remote, the accounts that can serve it, and where extensions keep data.
#[derive(Default)]
struct HostContext {
  remote: Option<String>,
  accounts: Accounts,
  project: Option<PathBuf>,
  data_root: Option<PathBuf>,
  /// Whether the user trusts the project, which decides what the extension may do for it.
  trusted: bool,
}

/// Where a view sits: what the app tells a panel about the open project (see [`PanelView::sync`]).
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Place {
  /// The project's remote, when it has one.
  pub remote: Option<String>,
  /// The project's folder.
  pub project: Option<PathBuf>,
  /// The folder under which extensions keep their data, for the profile of the window.
  pub data_root: Option<PathBuf>,
  /// Whether the user trusts the project.
  pub trusted: bool,
}

/// The app's side of what a panel may ask for (see [`Host`]): the open project's repository, requests to it with the user's account,
/// and the one document the extension keeps for the project.
struct WorkspaceHost {
  /// The extension the panel belongs to; it names the folder of its data.
  extension: String,
  context: Mutex<HostContext>,
  /// Whether the last request failed on the account's credentials (kept apart from the context, which is replaced on every sync).
  refused: std::sync::atomic::AtomicBool,
}

impl WorkspaceHost {
  /// A host for the panel of `extension`, which knows no project yet.
  fn new(extension: &str) -> Self {
    Self { extension: extension.to_string(), context: Mutex::default(), refused: std::sync::atomic::AtomicBool::new(false) }
  }

  /// Update the project, remote and accounts exposed to the running extension.
  fn set(&self, place: &Place, accounts: Accounts) {
    *self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = HostContext {
      remote: place.remote.clone(),
      accounts,
      project: place.project.clone(),
      data_root: place.data_root.clone(),
      trusted: place.trusted,
    };
  }

  /// Read a consistent snapshot of the current extension host connection.
  fn current(&self) -> (Option<String>, Accounts) {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (context.remote.clone(), context.accounts.clone())
  }

  /// The folder the extension keeps the files it attached to the open project in.
  fn attachment_dir(&self) -> Result<PathBuf, String> {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match (&context.data_root, &context.project) {
      (Some(root), Some(project)) => Ok(ws_extensions::attachment_dir(root, &self.extension, project)),
      _ => Err(tr("panelViewOpenProject").into()),
    }
  }

  /// The file an `attachment:NAME` reference of Markdown stands for; `None` for a name that is not one this app made.
  fn attachment_path(&self, name: &str) -> Option<PathBuf> {
    ws_extensions::is_attachment_name(name).then(|| self.attachment_dir().ok().map(|dir| dir.join(name)))?
  }

  /// The file the extension keeps its document in for the open project.
  fn data_file(&self) -> Result<PathBuf, String> {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match (&context.data_root, &context.project) {
      (Some(root), Some(project)) => Ok(ws_extensions::data_file(root, &self.extension, project)),
      _ => Err(tr("panelViewOpenProjectKeep").into()),
    }
  }
}

impl Host for WorkspaceHost {
  /// Everything that reaches outside the extension's own data waits for the user's trust in the project.
  fn allows(&self, capability: Capability) -> bool {
    !capability.needs_trust() || self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).trusted
  }

  /// The folder is only told for a project the user trusts.
  fn project_folder(&self) -> Option<PathBuf> {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    context.project.clone().filter(|_| context.trusted)
  }

  /// Resolve the open project to the repository available to the extension.
  fn repository(&self) -> Option<Repository> {
    let (remote, accounts) = self.current();
    let url = remote?;
    accounts.items.iter().find_map(|account| {
      let repository = RepoRef::for_account(account, &url)?;
      let path = ws_hosting::repository_api_path(account.provider, &repository)?;
      let provider = match account.provider {
        ws_hosting::Provider::GitHub => Provider::GitHub,
        ws_hosting::Provider::GitLab => Provider::GitLab,
        ws_hosting::Provider::AzureDevOps => Provider::AzureDevOps,
      };
      Some(Repository { provider, owner: repository.namespace, name: repository.name, url: url.clone(), path })
    })
  }

  /// The account that serves the open project, as the service named it.
  fn login(&self) -> Option<String> {
    let (remote, accounts) = self.current();
    let url = remote?;
    accounts.items.iter().find(|account| RepoRef::for_account(account, &url).is_some()).map(|account| account.username.clone())
  }

  /// Route an allowed extension request through the hosting account for the project.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    if !self.allows(Capability::Network) {
      return Err(NOT_TRUSTED.into());
    }
    let (remote, accounts) = self.current();
    let url = remote.ok_or(tr("commonProjectNo"))?;
    let (connection, repository) = accounts.for_remote(&url, &accounts.keychain()).ok_or(tr("commonTokenAccount"))?;
    // The kind of the failure is kept for the panel, which asks for it instead of reading the text.
    let result = ws_hosting::repository_request(&connection, &repository, method, path, body);
    self.refused.store(result.as_ref().is_err_and(ws_hosting::HostingError::is_credential_problem), std::sync::atomic::Ordering::Relaxed);
    result.map_err(|error| error.user_message())
  }

  /// Ask what the token of the open project's account may change, and say what to give it where it may not.
  fn write_refusals(&self) -> WriteRefusals {
    if !self.allows(Capability::Network) {
      return WriteRefusals::default();
    }
    let (remote, accounts) = self.current();
    let Some((connection, repository)) = remote.and_then(|url| accounts.for_remote(&url, &accounts.keychain())) else {
      return WriteRefusals::default();
    };
    let access = ws_hosting::write_access(&connection, &repository);
    let provider = connection.account.provider;
    // Only a certain refusal is reported; an unclear answer leaves the action to the service.
    WriteRefusals {
      issues: (access.issues == Some(false)).then(|| trf("panelViewTokenMayNotIssues", &[&provider.issue_permission()])),
      pulls: (access.pull_requests == Some(false)).then(|| trf("panelViewTokenMayNotPulls", &[&provider.pull_request_permission()])),
    }
  }

  /// Read GitHub Projects with the account that serves the open project.
  fn boards(&self, issue: Option<u64>) -> Result<Vec<Board>, String> {
    if !self.allows(Capability::Network) {
      return Err(NOT_TRUSTED.into());
    }
    let (remote, accounts) = self.current();
    let url = remote.ok_or(tr("commonProjectNo"))?;
    let (connection, repository) = accounts.for_remote(&url, &accounts.keychain()).ok_or(tr("commonTokenAccount"))?;
    let boards = ws_hosting::repository_boards(&connection, &repository, issue).map_err(|error| error.user_message())?;
    Ok(
      boards
        .into_iter()
        .map(|board| Board {
          number: board.number,
          title: board.title,
          url: board.url,
          closed: board.closed,
          description: board.description,
          status: board.status,
        })
        .collect(),
    )
  }

  /// Whether the last request failed on the account's credentials.
  fn credential_refused(&self) -> bool {
    self.refused.load(std::sync::atomic::Ordering::Relaxed)
  }

  /// Read the document saved for the open project.
  fn load_data(&self) -> Result<Option<Value>, String> {
    ws_extensions::read_data(&self.data_file()?)
  }

  /// Replace the document saved for the open project.
  fn save_data(&self, value: Value) -> Result<(), String> {
    ws_extensions::write_data(&self.data_file()?, &value)
  }

  /// Change the document of the open project as one step, so that a paired phone's writes are not lost.
  fn update_data(&self, change: &mut dyn FnMut(Option<Value>) -> Result<Option<Value>, String>) -> Result<(), String> {
    ws_extensions::update_data(&self.data_file()?, change)
  }

  /// Store an image beside the document of the open project.
  fn save_attachment(&self, bytes: &[u8]) -> Result<String, String> {
    ws_extensions::write_attachment(&self.attachment_dir()?, bytes)
  }
}

/// A text field of a view, kept between redraws so that what the user typed stays.
enum Field {
  Line(Entity<InputState>),
  Area(Entity<TextareaState>),
}

impl Field {
  /// Read the host input represented by a field before dispatching an extension event.
  fn value(&self, cx: &App) -> String {
    match self {
      Field::Line(input) => input.read(cx).value().to_string(),
      Field::Area(input) => input.read(cx).value().to_string(),
    }
  }
}

/// The panel behind a view; one event runs at a time.
type SharedPanel = Arc<Mutex<Box<dyn Panel>>>;

/// What one event of a panel produced: the view to draw, the number for the button, and what the panel asked the app to do.
struct Outcome {
  view: View,
  badge: Option<usize>,
  refresh_every: Option<Duration>,
  effects: Vec<Effect>,
}

/// What a view keeps for one project: its own panel and host, so that the state, the queue and the work still running for a project can
/// never show up in, or write data to, another project.
struct Slot {
  panel: SharedPanel,
  host: Arc<WorkspaceHost>,
  view: View,
  badge: Option<usize>,
  /// Events waiting for the panel, which handles one at a time.
  queue: VecDeque<Event>,
  busy: bool,
  /// The row a selection is still running on, with the text the panel gave it.
  pending_row: Option<(String, &'static str)>,
  /// How often the panel wants to be refreshed while it is shown.
  refresh_every: Option<Duration>,
  /// Where the panel was last told it is; it is asked to start again when that changes.
  place: Option<Place>,
  /// The text fields of this project's view, so that what was typed in one project never shows in another's.
  fields: HashMap<String, Field>,
  /// What the panel last put in each field, so that a field is only overwritten when it says something new.
  supplied: HashMap<String, String>,
  _subscriptions: HashMap<String, Subscription>,
}

impl Slot {
  /// A slot with a new panel of the extension that has read nothing yet.
  fn new(extension: &str, create: fn() -> Box<dyn Panel>) -> Self {
    let panel = create();
    Self {
      view: panel.view(),
      badge: panel.badge(),
      panel: Arc::new(Mutex::new(panel)),
      host: Arc::new(WorkspaceHost::new(extension)),
      queue: VecDeque::new(),
      busy: false,
      pending_row: None,
      refresh_every: None,
      place: None,
      fields: HashMap::new(),
      supplied: HashMap::new(),
      _subscriptions: HashMap::new(),
    }
  }
}

/// One view of an extension: its panel, and what it last drew.
pub(crate) struct PanelView {
  /// `extension/panel`, so that every element id is unique in the window.
  key: SharedString,
  extension: String,
  create: fn() -> Box<dyn Panel>,
  window: AnyWindowHandle,
  /// The project whose slot is in use (`slot`).
  project: Option<PathBuf>,
  /// The slot of the open project; its fields are what the view draws.
  slot: Slot,
  /// The slots of the projects that were left, which come back as they were when the project is opened again.
  away: HashMap<Option<PathBuf>, Slot>,
  /// The timer of a panel that asks to be refreshed often, with its interval; none for the other panels.
  poll: Option<(Duration, Task<()>)>,
}

/// What a view asks of the workspace that holds it.
pub(crate) enum PanelViewEvent {
  /// A panel asked for the box of a new conversation with this text.
  Compose(String),
  /// The panel asked for the Accounts page of the Settings.
  OpenAccounts,
  /// The panel was refused a capability and asks the user to trust the project.
  AskTrust,
  /// The interval the panel asked for has passed.
  RefreshDue,
  /// The panel asks the window to show an iOS simulator's screen.
  ShowDevice { id: String, name: String, detail: String },
}

impl EventEmitter<PanelViewEvent> for PanelView {}

impl PanelView {
  /// Create the view of the panel `spec` of the extension `extension`.
  pub fn new(extension: &str, spec: &PanelSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut this = Self {
      key: format!("{extension}/{}", spec.id).into(),
      extension: extension.to_string(),
      create: spec.create,
      window: window.window_handle(),
      project: None,
      slot: Slot::new(extension, spec.create),
      away: HashMap::new(),
      poll: None,
    };
    this.sync_fields(window, cx);
    this
  }

  /// The number the panel wants on its activity button; `None` when it reports none.
  pub fn badge(&self) -> Option<usize> {
    self.slot.badge
  }

  /// The page for the main area, if the panel has one right now.
  pub fn page(&self) -> Option<&Node> {
    self.slot.view.page.as_ref()
  }

  /// Tells the panel which project and repository are open (it is asked to start when that is a different place than before).
  pub fn sync(&mut self, place: Place, accounts: Accounts, cx: &mut Context<Self>) {
    // Another project: what was shown for the old one is put away and the new one's own state comes back at once (or starts empty), so
    // the view never shows the previous project's list while the new one is read.
    let switched = self.project != place.project;
    if switched {
      let fresh = self.away.remove(&place.project).unwrap_or_else(|| Slot::new(&self.extension, self.create));
      let left = std::mem::replace(&mut self.slot, fresh);
      let old = std::mem::replace(&mut self.project, place.project.clone());
      self.away.insert(old, left);
      // The text fields belong to the project that is shown; they need the window, which the caller may be holding, so this is deferred.
      let handle = self.window;
      cx.spawn(async move |this, cx| {
        let Some(view) = this.upgrade() else { return };
        let _ = handle.update(cx, |_, window, cx| view.update(cx, |this, cx| this.sync_fields(window, cx)));
      })
      .detach();
      // Events that were waiting when the project was left start again now that it is shown.
      self.pump(cx);
      self.sync_poll(cx);
    }
    self.slot.host.set(&place, accounts);
    if self.slot.place.as_ref() != Some(&place) {
      self.slot.place = Some(place);
      self.send_event(Event::Init, cx);
    } else if switched {
      // The data may have been written while the project was away, by a paired phone for one.
      self.refresh(cx);
    }
    cx.notify();
  }

  /// Starts, changes or stops the timer to match what the shown panel asks for. The timer only says that a refresh is due: the window
  /// knows whether this view is on screen.
  fn sync_poll(&mut self, cx: &mut Context<Self>) {
    let wanted = self.slot.refresh_every;
    if self.poll.as_ref().map(|(every, _)| *every) == wanted {
      return;
    }
    self.poll = wanted.map(|every| {
      let task = cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(every).await;
        if this.update(cx, |_, cx| cx.emit(PanelViewEvent::RefreshDue)).is_err() {
          break;
        }
      });
      (every, task)
    });
  }

  /// Asks the panel to read its data again, unless it is busy: a quiet nudge must never queue up behind the user's own actions.
  pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
    if self.slot.busy || !self.slot.queue.is_empty() || self.slot.place.is_none() {
      return;
    }
    self.send_event(Event::Refresh, cx);
  }

  /// The id of the row a selection event chooses.
  fn selected_row(event: &Event) -> Option<&str> {
    match event {
      Event::Select(id) => Some(id),
      _ => None,
    }
  }

  /// Asks the user to confirm an action of a row's menu when it has a question, then sends it to the panel.
  fn choose_action(&mut self, item: &str, action: &ItemAction, window: &mut Window, cx: &mut Context<Self>) {
    let event = Event::Menu { item: item.to_string(), action: action.id.clone() };
    self.confirm_then_send(event, action.confirm.clone(), window, cx);
  }

  /// Sends an event at once, or after the user agreed to the question that comes with it.
  fn confirm_then_send(&mut self, event: Event, confirm: Option<Confirm>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(confirm) = confirm else {
      self.send_event(event, cx);
      return;
    };
    let view = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (view, event, confirm) = (view.clone(), event.clone(), confirm.clone());
      alert
        .centered_modal()
        .title(tr(&confirm.title).to_string())
        .description(tr(&confirm.description).to_string())
        .confirm()
        .ok_text(tr(&confirm.ok).to_string())
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, _, cx| {
          let _ = view.update(cx, |this, cx| this.send_event(event.clone(), cx));
          true
        })
    });
  }

  /// Send an event to the panel, coalescing repeated typing and repeated choices of the same row.
  pub(crate) fn send_event(&mut self, event: Event, cx: &mut Context<Self>) {
    // A row that is being chosen is not chosen again by the clicks that follow.
    if let Some(id) = Self::selected_row(&event) {
      if self.slot.pending_row.as_ref().is_some_and(|(row, _)| row == id)
        || self.slot.queue.iter().any(|waiting| Self::selected_row(waiting) == Some(id))
      {
        return;
      }
    }
    if let Event::Input { id, .. } = &event {
      self.slot.queue.retain(|waiting| !matches!(waiting, Event::Input { id: waiting_id, .. } if waiting_id == id));
    }
    self.slot.queue.push_back(event);
    self.pump(cx);
  }

  /// Runs the next waiting event on a background thread; its result comes back to `finish`.
  fn pump(&mut self, cx: &mut Context<Self>) {
    if self.slot.busy {
      return;
    }
    let Some(event) = self.slot.queue.pop_front() else { return };
    self.slot.busy = true;
    let fields = Fields(self.slot.fields.iter().map(|(id, field)| (id.clone(), field.value(cx))).collect());
    let panel = self.slot.panel.clone();
    // The row's text is asked for before the work starts, so that the row shows it while the work runs.
    self.slot.pending_row = {
      let panel = panel.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      panel.pending_row(&event).zip(panel.pending(&event))
    };
    cx.notify();
    let host = self.slot.host.clone();
    // The project the work belongs to: its result must not be drawn for another project that is open by the time it ends.
    let project = self.project.clone();
    let work = cx.background_executor().spawn(async move {
      let mut panel = panel.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      let effects = panel.update(&event, &fields, host.as_ref());
      Outcome { view: panel.view(), badge: panel.badge(), refresh_every: panel.refresh_every(), effects }
    });
    let handle = self.window;
    cx.spawn(async move |this, cx| {
      let outcome = work.await;
      let Some(view) = this.upgrade() else { return };
      let _ = handle.update(cx, |_, window, cx| view.update(cx, |this, cx| this.finish(project, outcome, window, cx)));
    })
    .detach();
  }

  /// Applies what a panel's update produced.
  fn finish(&mut self, project: Option<PathBuf>, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
    // Work of a project that was left meanwhile only updates what that project shows when it comes back.
    let current = self.project == project;
    let slot = if current { Some(&mut self.slot) } else { self.away.get_mut(&project) };
    if let Some(slot) = slot {
      slot.busy = false;
      slot.pending_row = None;
      slot.view = outcome.view;
      slot.badge = outcome.badge;
      slot.refresh_every = outcome.refresh_every;
    }
    if current {
      self.sync_fields(window, cx);
      self.sync_poll(cx);
    }
    for effect in outcome.effects {
      match effect {
        Effect::Notify(message) => window.push_notification(Notification::info(tr(&message).to_string()), cx),
        Effect::Error(message) => window.push_notification(crate::failure(tr(&message).to_string()), cx),
        Effect::OpenUrl(url) => cx.open_url(&url),
        Effect::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
        Effect::PickImage => self.pick_image(cx),
        Effect::PickFile { id, prompt } => self.pick_file(id, prompt, cx),
        // The view does not own the Settings window, so it tells the workspace that holds it.
        Effect::OpenAccounts => cx.emit(PanelViewEvent::OpenAccounts),
        Effect::AskTrust => cx.emit(PanelViewEvent::AskTrust),
        Effect::Compose(text) => cx.emit(PanelViewEvent::Compose(text)),
        // The screen of a device is the window's to draw: the view only passes the request on.
        Effect::ShowDevice { id, name, detail } => cx.emit(PanelViewEvent::ShowDevice { id, name, detail }),
        // Follow-up work only makes sense for the project that is shown; the view it asked for is already applied above.
        Effect::Queue(event) => {
          if current {
            self.send_event(event, cx);
          }
        }
        Effect::Task(task) => {
          let view = cx.entity().downgrade();
          let dialog = cx.new(|_| {
            TaskDialog::new(task.clone(), move |cx| {
              // The panel reads again when the job has ended, whatever came of it.
              let _ = view.update(cx, |this, cx| this.send_event(Event::Init, cx));
            })
          });
          window.open_dialog(cx, move |surface, _, _| {
            surface
              .centered_modal()
              .title(tr(&task.title()).to_string())
              .close_button(false)
              .overlay_closable(false)
              .keyboard(false)
              .child(dialog.clone())
          });
        }
      }
    }
    cx.notify();
    if current {
      self.pump(cx);
    }
  }

  /// Asks the user for a file and tells the panel which one was chosen.
  fn pick_file(&mut self, id: String, prompt: String, cx: &mut Context<Self>) {
    let picked =
      cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr(&prompt).to_string().into()) });
    cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      let _ = this.update(cx, |this, cx| this.send_event(Event::File { id, path }, cx));
    })
    .detach();
  }

  /// Asks the user for an image file and hands its bytes to the panel as an attachment.
  fn pick_image(&mut self, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    let handle = self.window;
    cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      // Reading the file stays off the interface thread; a photo can be large.
      let bytes = cx.background_spawn(async move { std::fs::read(&path) }).await;
      match bytes {
        Ok(bytes) => {
          let _ = this.update(cx, |this, cx| this.send_event(Event::Attach(bytes), cx));
        }
        // A file that cannot be read is told to the user, not only dropped.
        Err(error) => {
          let _ = handle.update(cx, |_, window, cx| window.push_notification(crate::failure(trf("panelViewReadImageFailed", &[&error])), cx));
        }
      }
    })
    .detach();
  }

  /// Synchronize visible fields, retiring their values and subscriptions when the script removes them.
  fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let view = self.slot.view.clone();
    let mut nodes = Vec::new();
    for root in [Some(&view.sidebar), view.page.as_ref()].into_iter().flatten() {
      root.walk(&mut |node| nodes.push(node.clone()));
    }
    let visible: HashSet<_> = nodes.iter().filter_map(|node| if let Node::Input { id, .. } = node { Some(id) } else { None }).collect();
    self.slot.fields.retain(|id, _| visible.contains(id));
    self.slot.supplied.retain(|id, _| visible.contains(id));
    self.slot._subscriptions.retain(|id, _| visible.contains(id));
    for node in nodes {
      // Reconcile only input fields here; the Kit owns scroll state in the window.
      if let Node::Input { id, placeholder, value, lines, live, .. } = node {
        if !self.slot.fields.contains_key(&id) {
          let field = if lines > 1 {
            let area = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr(&placeholder).to_string()));
            // A live text area tells the script at every change, as a live line does; the editor of a note saves from it.
            if live {
              let field_id = id.clone();
              let subscription = cx.subscribe(&area, move |this, area, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                  let value = area.read(cx).value().to_string();
                  this.send_event(Event::Input { id: field_id.clone(), value }, cx);
                }
              });
              self.slot._subscriptions.insert(id.clone(), subscription);
            }
            Field::Area(area)
          } else {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr(&placeholder).to_string()));
            // A live field tells the panel at every change; Enter in any one-line field sends `Click("enter:ID")`, so that a box with a
            // send button can also be sent from the keyboard.
            let field_id = id.clone();
            let subscription = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| match event {
              InputEvent::Change if live => {
                let value = input.read(cx).value().to_string();
                this.send_event(Event::Input { id: field_id.clone(), value }, cx);
              }
              InputEvent::PressEnter { .. } => this.send_event(Event::Click(format!("enter:{field_id}")), cx),
              _ => {}
            });
            self.slot._subscriptions.insert(id.clone(), subscription);
            Field::Line(input)
          };
          self.slot.fields.insert(id.clone(), field);
        }
        if self.slot.supplied.get(&id) != Some(&value) {
          self.slot.supplied.insert(id.clone(), value.clone());
          match self.slot.fields.get(&id) {
            Some(Field::Line(input)) => input.update(cx, |input, cx| input.set_value(value, window, cx)),
            Some(Field::Area(input)) => input.update(cx, |input, cx| input.set_value(value, window, cx)),
            None => {}
          }
        }
      }
    }
  }
}

/// Text of a panel that may be the user's own (a description, the second line of a row): only a whole sentence or phrase the catalog
/// knows is translated, so that a one-word name such as a label stays as it was written.
fn phrase(text: &str) -> &str {
  if text.contains(' ') {
    tr(text)
  } else {
    text
  }
}

/// The color of a tone.
fn tone_color(tone: Tone, cx: &App) -> Option<Hsla> {
  let theme = cx.theme();
  match tone {
    Tone::Normal => None,
    Tone::Muted => Some(theme.muted_foreground),
    Tone::Success => Some(theme.success),
    Tone::Danger => Some(theme.danger),
    Tone::Warning => Some(theme.warning),
    Tone::Accent => Some(theme.primary),
  }
}

/// Whether `node` or something in it is the button `id`.
fn holds_button(node: &Node, id: &str) -> bool {
  let mut found = false;
  node.walk(&mut |inner| found |= matches!(inner, Node::Button { id: button, .. } if button == id));
  found
}

/// The entries of a panel's menu in the app's menu; choosing one is a press of the panel's button with its id.
fn menu_entries(menu: Menu, entries: &[MenuEntry], view: &WeakEntity<PanelView>, window: &mut Window, cx: &mut App) -> Menu {
  entries.iter().fold(menu, |menu, entry| match entry {
    MenuEntry::Heading(text) => menu.label(tr(text).to_string()),
    MenuEntry::Separator => menu.separator(),
    MenuEntry::Choice { id, label, icon, checked, translate } => {
      let label = if *translate { tr(label).to_string() } else { label.clone() };
      let item = PopupMenuItem::new(label).checked(*checked);
      let item = match icon {
        Some(icon) => item.icon(Icon::empty().path(SharedString::from(icon.clone()))),
        None => item,
      };
      let (view, event) = (view.clone(), Event::Click(id.clone()));
      menu.item(item.on_click(move |_, _, cx| {
        let _ = view.update(cx, |this, cx| this.send_event(event.clone(), cx));
      }))
    }
    MenuEntry::Submenu { label, icon, entries } => {
      let (entries, view) = (entries.clone(), view.clone());
      let icon = icon.clone().map(|icon| Icon::empty().path(SharedString::from(icon)));
      menu.submenu_with_icon(icon, tr(label).to_string(), window, cx, move |menu, window, cx| menu_entries(menu, &entries, &view, window, cx))
    }
  })
}

/// Gives a row the context menu with its actions, when it has any.
fn with_actions<E>(row: E, id: &str, actions: &[ItemAction], view: &Entity<PanelView>, data: &PanelView, cx: &App) -> AnyElement
where
  E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
  if actions.is_empty() {
    return row.into_any_element();
  }
  let (view, item, actions) = (view.downgrade(), id.to_string(), actions.to_vec());
  let busy = data.slot.pending_row.is_some() || data.slot.busy;
  row.native_context_menu(
    move |menu, _, _| {
      actions.iter().fold(menu, |menu, action| {
        let (view, item, action) = (view.clone(), item.clone(), action.clone());
        let entry = PopupMenuItem::new(tr(&action.label).to_string()).disabled(busy);
        let entry = match &action.icon {
          Some(icon) => entry.icon(Icon::empty().path(icon.clone())),
          None => entry,
        };
        menu.item(entry.on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.choose_action(&item, &action, window, cx));
        }))
      })
    },
    cx,
  )
}

/// A row of a review list: the title over the state, the author, the age and the number, as a rounded block.
fn draw_entry(entry: &Entry, view: &Entity<PanelView>, data: &PanelView, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let pending = data.slot.pending_row.as_ref().is_some_and(|(row, _)| row == &entry.id);
  let (target, event) = (view.clone(), Event::Select(entry.id.clone()));
  // The first letter only: a name of several words would give two.
  let initial: String = entry.author.chars().take(1).collect();
  let title = h_flex()
    .w_full()
    .gap_2()
    .items_start()
    .child(div().flex_1().min_w_0().child(Label::new(entry.title.clone()).font_weight(FontWeight::MEDIUM)))
    .when(entry.pinned, |row| row.child(Icon::empty().path("icons/pin.svg").size_3p5().text_color(palette.text_secondary)))
    .when(pending, |row| row.child(Spinner::new().xsmall()));
  let meta = h_flex()
    .w_full()
    .gap_1p5()
    .items_center()
    .text_size(FONT_SIZE_SM)
    .text_color(palette.text_secondary)
    .when_some(entry.icon.clone(), |row, icon| {
      let color = tone_color(entry.tone, cx).unwrap_or(palette.text_secondary);
      row.child(Icon::empty().path(SharedString::from(icon)).size_3p5().text_color(color))
    })
    .when(!initial.is_empty(), |row| row.child(Avatar::new().name(initial).xsmall()))
    .child(div().min_w_0().truncate().child(entry.author.clone()))
    .when(!entry.when.is_empty(), |row| row.child("·").child(div().flex_none().child(entry.when.clone())))
    .child(div().flex_1())
    .child(div().flex_none().child(entry.number.clone()));
  let row = v_flex()
    .id(SharedString::from(format!("{}-entry-{}", data.key, entry.id)))
    .keyboard_row(cx)
    .aria_label(entry.title.clone())
    .w_full()
    .gap_1p5()
    .px_3()
    .py_2()
    .rounded_lg()
    .cursor_pointer()
    .when(entry.selected || pending, |row| row.bg(palette.selected))
    .hover(|row| row.bg(if entry.selected { palette.selected_hover } else { palette.hover }))
    .child(title)
    .child(meta)
    .on_click(move |_, _, cx| target.update(cx, |this, cx| this.send_event(event.clone(), cx)));
  div().w_full().px_1p5().child(with_actions(row, &entry.id, &entry.menu, view, data, cx)).into_any_element()
}

/// The points of a timeline, each beside a dot on a line that runs down the left.
fn draw_timeline(moments: &[Moment], cx: &App) -> AnyElement {
  let palette = colors(cx);
  v_flex()
    .w_full()
    .children(moments.iter().map(|moment| {
      h_flex()
        .w_full()
        .gap_3()
        .items_stretch()
        .child(
          v_flex()
            .flex_none()
            .items_center()
            .child(div().mt_1p5().size_2().rounded_full().border_1().border_color(palette.text_secondary))
            .child(div().flex_1().w_px().bg(palette.border)),
        )
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .pb_4()
            .gap_0p5()
            .child(Label::new(moment.title.clone()).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(moment.when.clone()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
            .when(!moment.text.is_empty(), |column| column.child(Label::new(moment.text.clone()).text_color(palette.text_secondary))),
        )
    }))
    .into_any_element()
}

/// What a person wrote, in a bordered block: who and when in a tinted header with its badge and menu, the content under it.
fn draw_post(post: &Post, view: &Entity<PanelView>, data: &PanelView, cx: &App) -> AnyElement {
  let palette = colors(cx);
  // The first letter only: a name of several words would give two.
  let initial: String = post.author.chars().take(1).collect();
  let header = h_flex()
    .w_full()
    .gap_2()
    .px_3()
    .py_1p5()
    .items_center()
    .bg(palette.surface_alt)
    .border_b_1()
    .border_color(palette.border)
    .when(!initial.is_empty(), |row| row.child(Avatar::new().name(initial).xsmall()))
    .child(Label::new(post.author.clone()).font_weight(FontWeight::SEMIBOLD))
    .child(div().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(post.meta.clone()))
    .child(div().flex_1())
    .when(!post.badge.is_empty(), |row| {
      row.child(
        div()
          .flex_none()
          .px_1p5()
          .rounded_full()
          .border_1()
          .border_color(palette.border)
          .text_size(FONT_SIZE_SM)
          .text_color(palette.text_secondary)
          .child(tr(&post.badge).to_string()),
      )
    })
    .when(!post.menu.is_empty(), |row| {
      let (weak, entries) = (view.downgrade(), post.menu.clone());
      row.child(
        Button::new(SharedString::from(format!("{}-{}-menu", data.key, post.id)))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/ellipsis.svg").text_color(cx.theme().muted_foreground))
          .accessibility_label(tr("commonMore").to_string())
          .native_dropdown_menu(move |menu, window, cx| menu_entries(menu, &entries, &weak, window, cx)),
      )
    });
  // The id scopes the ids of the content, so that the Markdown of one block never takes the state of another's.
  v_flex()
    .id(SharedString::from(format!("{}-post-{}", data.key, post.id)))
    .w_full()
    .rounded_md()
    .border_1()
    .border_color(palette.border)
    .overflow_hidden()
    .child(header)
    .child(v_flex().w_full().px_3().py_3().gap_3().children(post.children.iter().map(|child| draw(child, view, data, cx))))
    .into_any_element()
}

/// The width of a column of text that is comfortable to read, in `rem` so that it follows the interface size.
const READING_WIDTH: f32 = 48.;

/// The width of the column at the right of a [`Node::Split`], in `rem`.
const SIDE_WIDTH: f32 = 18.;

/// Draws one element of a view.
fn draw(node: &Node, view: &Entity<PanelView>, data: &PanelView, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let send = |event: Event| {
    let view = view.clone();
    move |_: &ClickEvent, _: &mut Window, cx: &mut App| view.update(cx, |this, cx| this.send_event(event.clone(), cx))
  };
  match node {
    Node::Column { children, gap, pad } => {
      // Bound columns that host a viewport so the toolbar stays outside the scrolling content.
      let column = v_flex()
        .w_full()
        .when(children.iter().any(|child| matches!(child, Node::Scroll { .. } | Node::Split { .. } | Node::Input { fill: true, .. })), |column| {
          column.flex_1().min_h_0()
        })
        .children(children.iter().map(|child| draw(child, view, data, cx)));
      let column = match gap {
        Gap::None => column,
        Gap::Small => column.gap_1p5(),
        Gap::Medium => column.gap_3(),
        Gap::Large => column.gap_4(),
      };
      column.when(*pad, |column| if *gap == Gap::Large { column.p_6() } else { column.p_3() }).into_any_element()
    }
    Node::Row { children, gap, between, center, wrap } => {
      // A row that spreads its parts (a list row: the text on the left, the controls on the right) gives the text the room that is left and
      // cuts it with an ellipsis, and keeps the controls at their own size, so a long name never pushes a button out of the row.
      let row = h_flex().items_center().children(children.iter().map(|child| match child {
        // A field takes the room that is left, like the text: with no size of its own it would shrink to nothing.
        Node::Input { .. } if *between => div().flex_1().min_w_0().child(draw(child, view, data, cx)).into_any_element(),
        Node::Column { .. } | Node::Text { .. } if *between => {
          div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(draw(child, view, data, cx)).into_any_element()
        }
        _ if *between => div().flex_none().child(draw(child, view, data, cx)).into_any_element(),
        _ => draw(child, view, data, cx),
      }));
      let row = match gap {
        Gap::None => row,
        Gap::Small => row.gap_1p5(),
        Gap::Medium => row.gap_3(),
        Gap::Large => row.gap_4(),
      };
      let row = row.when(*between, |row| row.justify_between()).when(*center, |row| row.justify_center()).when(*wrap, |row| row.flex_wrap());
      // A list row with a button whose work is running fades, and says what is being done over a moving bar.
      let working = data.slot.pending_row.as_ref().filter(|(id, label)| *between && !label.is_empty() && holds_button(node, id));
      match working {
        Some((id, label)) => v_flex()
          .gap_1p5()
          .child(row.opacity(0.4))
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().flex_1().child(Progress::new(SharedString::from(format!("working-{id}"))).loading(true).xsmall()))
              .child(div().flex_none().text_xs().text_color(colors(cx).text_secondary).child(tr(label).to_string())),
          )
          .into_any_element(),
        None => row.into_any_element(),
      }
    }
    Node::Text { text, style, tone } => {
      // A title is what the user or a service wrote; other text may be the extension's own words.
      let shown = if *style == TextStyle::Title { text.as_str() } else { phrase(text) };
      let label = Label::new(shown.to_string());
      let label = match style {
        TextStyle::Body => label,
        TextStyle::Title => label.text_2xl().font_weight(FontWeight::SEMIBOLD),
        TextStyle::Bold => label.font_weight(FontWeight::SEMIBOLD),
        TextStyle::Small => label.text_size(FONT_SIZE_SM),
      };
      label.when_some(tone_color(*tone, cx), |label, color| label.text_color(color)).into_any_element()
    }
    Node::Badge { text, tone } => {
      let color = tone_color(*tone, cx).unwrap_or(palette.text_secondary);
      div().flex_none().px_1p5().rounded_md().bg(color.opacity(0.14)).text_size(FONT_SIZE_SM).text_color(color).child(text.clone()).into_any_element()
    }
    Node::Heading { text, count } => {
      section_heading(tr(text).to_string(), (!count.is_empty()).then(|| count.clone().into()), &palette).into_any_element()
    }
    Node::Button { id, label, icon, style, disabled, tooltip, confirm } => {
      let button = Button::new(SharedString::from(format!("{}-{id}", data.key))).disabled(*disabled);
      // An icon-only button is as large as the toolbar buttons of the explorer, so it is easy to hit.
      let button = if label.is_empty() { button.ghost().small() } else { button.small().label(tr(label).to_string()) };
      let button = match style {
        ButtonStyle::Primary => button.primary(),
        ButtonStyle::Outline if label.is_empty() => button,
        ButtonStyle::Outline => button.outline(),
        ButtonStyle::Ghost => button.ghost(),
      };
      // Every refresh of a panel turns its mark when clicked.
      if label.is_empty() && icon.as_deref() == Some(REFRESH_ICON) {
        let (view, event) = (view.clone(), Event::Click(id.clone()));
        let button =
          button.size_7().when(!tooltip.is_empty(), |button| button.tooltip(tr(tooltip).to_string()).accessibility_label(tr(tooltip).to_string()));
        let confirm = confirm.clone();
        return SpinButton::new(format!("{}-{id}-turns", data.key), button, cx.theme().muted_foreground, move |_, window, cx| {
          view.update(cx, |this, cx| this.confirm_then_send(event.clone(), confirm.clone(), window, cx))
        })
        .into_any_element();
      }
      // An extension may give an icon button no words at all; its id is then the closest thing to a name.
      let unnamed = label.is_empty() && tooltip.is_empty();
      button
        .when(unnamed, |button| button.accessibility_label(id.replace(['-', '_'], " ")))
        .when_some(icon.clone(), |button, icon| {
          // Icon-only buttons use the muted color of the explorer toolbar, so they stay quieter than the heading beside them.
          let glyph = Icon::empty().path(SharedString::from(icon));
          button.icon(if label.is_empty() { glyph.text_color(cx.theme().muted_foreground) } else { glyph.size_4() })
        })
        .when(!tooltip.is_empty(), |button| button.tooltip(tr(tooltip).to_string()).accessibility_label(tr(tooltip).to_string()))
        .on_click({
          let (view, event, confirm) = (view.clone(), Event::Click(id.clone()), confirm.clone());
          move |_, window, cx| view.update(cx, |this, cx| this.confirm_then_send(event.clone(), confirm.clone(), window, cx))
        })
        .into_any_element()
    }
    Node::Input { id, fill, attach, .. } => match data.slot.fields.get(id) {
      Some(Field::Line(input)) => soft_input(input, cx).bg(palette.background).into_any_element(),
      Some(Field::Area(input)) => {
        let area = soft_textarea(input, cx);
        // A field that takes attachments keeps the images (or copied image files) out of the text and gives them to the panel.
        let area = if *attach {
          let view = view.downgrade();
          area.on_paste(move |item, _, cx| {
            let Some(bytes) = pasted_image(item) else { return false };
            let _ = view.update(cx, |this, cx| this.send_event(Event::Attach(bytes), cx));
            true
          })
        } else {
          area
        };
        // A filling field takes the height its column has left; any other keeps the height of the field.
        if *fill {
          area.flex_1().min_h_0().into_any_element()
        } else {
          area.into_any_element()
        }
      }
      None => div().into_any_element(),
    },
    // Markdown is drawn formatted; the files an image names are looked up among the ones this view's panel attached.
    Node::Markdown { text } => {
      let host = data.slot.host.clone();
      TextView::markdown(SharedString::from(format!("{}-markdown", data.key)), text.clone())
        .selectable(true)
        .style(TextViewStyle::default().code_block(crate::components::code_block_room()))
        .code_block_actions(crate::components::code_block_actions)
        .image_source(move |uri| match uri.as_ref().strip_prefix("attachment:").and_then(|name| host.attachment_path(name)) {
          Some(path) => ImageSource::Resource(Resource::Path(path.into())),
          None => ImageSource::Resource(Resource::Uri(uri.clone())),
        })
        .into_any_element()
    }
    Node::Tabs { id, items, value } => {
      // The tabs of the Git panel: underlined, each as wide as the others.
      let ids: Vec<String> = items.iter().map(|(item, _)| item.clone()).collect();
      let (view, id) = (view.clone(), id.clone());
      TabBar::new(SharedString::from(format!("{}-{id}", data.key)))
        .underline()
        .selected_index(items.iter().position(|(item, _)| item == value).unwrap_or(0))
        .on_click(move |index: &usize, _, cx| {
          if let Some(item) = ids.get(*index) {
            let event = Event::Tab { id: id.clone(), value: item.clone() };
            view.update(cx, |this, cx| this.send_event(event, cx));
          }
        })
        .children(items.iter().map(|(_, label)| Tab::new().cursor_pointer().flex_1().justify_center().label(tr(label).to_string())))
        .into_any_element()
    }
    // A card of rows: each child in a compact row of its own, divided from the one above by a line.
    Node::Card { children } => v_flex()
      .w_full()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(palette.surface_alt)
      .overflow_hidden()
      .children(children.iter().enumerate().map(|(index, child)| {
        div().w_full().px_3().py_1p5().when(index > 0, |row| row.border_t_1().border_color(palette.border)).child(draw(child, view, data, cx))
      }))
      .into_any_element(),
    Node::List { children } => v_flex().w_full().children(children.iter().map(|child| draw(child, view, data, cx))).into_any_element(),
    Node::Item { id, title, subtitle, icon, tone, selected, menu } => {
      // The row the panel is working on shows its own text and a spinner in place of the subtitle.
      let pending = data.slot.pending_row.as_ref().filter(|(row, _)| row == id).map(|(_, label)| *label);
      let row = h_flex()
        .id(SharedString::from(format!("{}-item-{id}", data.key)))
        .keyboard_row(cx)
        .aria_label(title.clone())
        .w_full()
        .gap_3()
        .px_3()
        .py_2()
        .items_center()
        .border_b_1()
        .border_color(row_divider(&palette))
        .cursor_pointer()
        .when(*selected || pending.is_some(), |row| row.bg(palette.selected))
        .hover(|row| row.bg(if *selected { palette.selected_hover } else { palette.hover }))
        // The icon sits in the same bordered tile as the rows of the Extensions list.
        .when_some(icon.clone(), |row, icon| row.child(icon_tile(SharedString::from(icon), tone_color(*tone, cx), &palette)))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(title.clone()).font_weight(FontWeight::SEMIBOLD).truncate())
            .when_some(pending.filter(|label| !label.is_empty()), |column, label| {
              column.child(
                h_flex()
                  .gap_1p5()
                  .items_center()
                  .child(Spinner::new().xsmall())
                  .child(Label::new(tr(label)).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
              )
            })
            .when(pending.is_none_or(|label| label.is_empty()) && !subtitle.is_empty(), |column| {
              column.child(Label::new(phrase(subtitle).to_string()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate())
            }),
        )
        // A row whose work has no words of its own shows only a small spinner at its end, so the row keeps its text.
        .when(pending == Some(""), |row| row.child(Spinner::new().xsmall()))
        .on_click(send(Event::Select(id.clone())));
      with_actions(row, id, menu, view, data, cx)
    }
    Node::Spinner { text } => h_flex()
      .gap_2()
      .p_3()
      .items_center()
      .child(Spinner::new().small())
      .child(Label::new(tr(text).to_string()).text_color(palette.text_secondary))
      .into_any_element(),
    // Placeholder rows with the shape of an item: a tile, a title line and a shorter second line.
    Node::Skeleton { rows } => v_flex()
      .w_full()
      .children((0..*rows).map(|row| {
        h_flex()
          .id(SharedString::from(format!("{}-skeleton-{row}", data.key)))
          .w_full()
          .gap_3()
          .px_3()
          .py_2()
          .items_center()
          .border_b_1()
          .border_color(row_divider(&palette))
          .child(Skeleton::new().size_10().rounded_md().flex_none())
          .child(v_flex().flex_1().min_w_0().gap_1p5().child(Skeleton::new().h_4().w_3_4()).child(Skeleton::new().h_3().w_1_2()))
      }))
      .into_any_element(),
    Node::Empty { title, description, icon } => Empty::new()
      .w_full()
      .py_8()
      .child(
        EmptyHeader::new()
          .when(!icon.is_empty(), |header| {
            header.media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path(SharedString::from(icon.clone()))))
          })
          .title(EmptyTitle::new().child(tr(title).to_string()))
          .when(!description.is_empty(), |header| header.description(EmptyDescription::new().child(tr(description).to_string()))),
      )
      .into_any_element(),
    // Let the Kit measure overflow and keep the scroll position under the extension's stable view ID.
    Node::Scroll { id, children } => v_flex()
      .w_full()
      .flex_1()
      .min_h_0()
      .bg(crate::theme::surface(palette.background, cx))
      .children(children.iter().map(|child| draw(child, view, data, cx)))
      .overflow_y_scrollbar()
      .id(SharedString::from(format!("{}-scroll-{id}", data.key)))
      .into_any_element(),
    Node::Divider => div().w_full().h_px().flex_none().bg(palette.border).into_any_element(),
    Node::Menu { id, icon, tooltip, entries } => {
      let (weak, entries) = (view.downgrade(), entries.clone());
      Button::new(SharedString::from(format!("{}-{id}", data.key)))
        .ghost()
        .small()
        .icon(Icon::empty().path(SharedString::from(icon.clone())).text_color(cx.theme().muted_foreground))
        .tooltip(tr(tooltip).to_string())
        .accessibility_label(tr(tooltip).to_string())
        .native_dropdown_menu(move |menu, window, cx| menu_entries(menu, &entries, &weak, window, cx))
        .into_any_element()
    }
    Node::Segments { id, items, value } => {
      let ids: Vec<String> = items.iter().map(|(item, ..)| item.clone()).collect();
      let (view, id) = (view.clone(), id.clone());
      let tabs = TabBar::new(SharedString::from(format!("{}-{id}", data.key)))
        .segmented()
        .small()
        .selected_index(items.iter().position(|(item, ..)| item == value).unwrap_or(0))
        .on_click(move |index: &usize, _, cx| {
          if let Some(item) = ids.get(*index) {
            let event = Event::Tab { id: id.clone(), value: item.clone() };
            view.update(cx, |this, cx| this.send_event(event, cx));
          }
        })
        .children(items.iter().map(|(_, label, count)| {
          let label = tr(label);
          let label = if count.is_empty() { label.to_string() } else { format!("{label} {count}") };
          Tab::new().cursor_pointer().label(label)
        }));
      // As wide as its choices, not as its column.
      h_flex().flex_none().child(tabs).into_any_element()
    }
    Node::Entry(entry) => draw_entry(entry, view, data, cx),
    Node::Timeline { moments } => draw_timeline(moments, cx),
    Node::Reading { children } => h_flex()
      .w_full()
      .justify_center()
      .child(v_flex().w_full().max_w(rems(READING_WIDTH)).gap_4().px_6().py_4().children(children.iter().map(|child| draw(child, view, data, cx))))
      .into_any_element(),
    // The number follows the last word of the heading, so both are one run of text that wraps together.
    Node::Title { text, number } => {
      let whole = format!("{text} {number}");
      let muted = HighlightStyle { color: Some(palette.text_secondary), ..HighlightStyle::default() };
      let range = text.len() + 1..whole.len();
      div()
        .w_full()
        .text_2xl()
        .line_height(relative(1.3))
        .font_weight(FontWeight::SEMIBOLD)
        .child(StyledText::new(whole).with_highlights([(range, muted)]))
        .into_any_element()
    }
    Node::Post(post) => draw_post(post, view, data, cx),
    // The side keeps its width and the main content takes the rest; both are bounded in height so that each scrolls by itself.
    Node::Split { main, side } => h_flex()
      .w_full()
      .flex_1()
      .min_h_0()
      .items_stretch()
      .child(v_flex().flex_1().min_w_0().min_h_0().child(draw(main, view, data, cx)))
      .child(v_flex().w(rems(SIDE_WIDTH)).flex_none().min_h_0().border_l_1().border_color(palette.border).child(draw(side, view, data, cx)))
      .into_any_element(),
  }
}

impl Render for PanelView {
  /// Render the extension's sidebar with the controls permitted by its view model.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity();
    let content = draw(&self.slot.view.sidebar, &view, self, cx);
    // Work is shown on the row it concerns, not in a bar that appears and goes while the user types.
    v_flex().size_full().text_size(FONT_SIZE).child(content)
  }
}

/// The bytes of an image on the clipboard: a copied picture, or a copied image file. `None` when the clipboard holds neither.
fn pasted_image(item: &ClipboardItem) -> Option<Vec<u8>> {
  item.entries().iter().find_map(|entry| match entry {
    ClipboardEntry::Image(image) => Some(image.bytes.clone()),
    // A file copied in Finder: only a file that is an image, and a small one, is read on the interface thread.
    ClipboardEntry::ExternalPaths(paths) => paths.paths().iter().find_map(|path| {
      let extension = path.extension()?.to_string_lossy().to_lowercase();
      (matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") && std::fs::metadata(path).ok()?.len() <= 16 * 1024 * 1024)
        .then(|| std::fs::read(path).ok())?
    }),
    _ => None,
  })
}

/// The page of a view, in the main area.
pub(crate) struct PanelPage {
  view: Entity<PanelView>,
  _observer: Subscription,
}

impl PanelPage {
  /// Observe the scripted sidebar state for updates to the main page.
  pub fn new(view: Entity<PanelView>, cx: &mut Context<Self>) -> Self {
    let observer = cx.observe(&view, |_, _, cx| cx.notify());
    Self { view, _observer: observer }
  }

  /// Have the panel read its lists again, because something outside it changed them.
  pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
    self.view.update(cx, |view, cx| view.send_event(Event::Click("refresh".into()), cx));
  }

  /// Tells the Simulator's panel that its pane was opened, so that it asks for the default device.
  pub(crate) fn open_default_device(&mut self, cx: &mut Context<Self>) {
    self.view.update(cx, |view, cx| view.send_event(Event::Click("open-default".into()), cx));
  }
}

impl Render for PanelPage {
  /// Render the extension's contribution to the workspace main area.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let data = self.view.read(cx);
    let palette = colors(cx);
    let content = match data.page() {
      Some(page) => draw(page, &self.view, data, cx),
      None => Empty::new().size_full().child(EmptyHeader::new().title(EmptyTitle::new().child(tr("panelViewNothingSelected")))).into_any_element(),
    };
    v_flex().size_full().bg(crate::theme::surface(palette.background, cx)).text_size(FONT_SIZE).child(content)
  }
}
