//! The views of extensions that have their own code. An extension's script (see `ws-extensions`) keeps a state, reacts to events and
//! returns what to show as plain elements; this file runs it off the interface thread and draws those elements with the app's own
//! components, in the sidebar and the main area. The script never touches the interface, so an extension that is switched off or
//! removed simply has no view any more.

use crate::{
  components::{soft_input, soft_textarea, CenteredModal as _},
  theme::{colors, row_divider, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState, TextareaState},
    label::Label,
    menu::{ContextMenuExt as _, PopupMenuItem},
    notification::Notification,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    tab::{Tab, TabBar},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use serde_json::{json, Value};
use std::{
  collections::{HashMap, HashSet, VecDeque},
  sync::{Arc, Mutex},
};
use ws_extensions::{ButtonStyle, Effect, Gap, Host, Manifest, Node, Script, TextStyle, Tone, Update, View};
use ws_hosting::{Accounts, Provider, RepoRef};

/// What the host of a script knows: the open project's remote and the accounts that can serve it.
#[derive(Default)]
struct HostContext {
  remote: Option<String>,
  accounts: Accounts,
}

/// The app's side of what a script may ask for (see [`Host`]): the open project's repository, and requests to it with the user's account.
#[derive(Default)]
struct WorkspaceHost(Mutex<HostContext>);

impl WorkspaceHost {
  /// Update the remote and accounts exposed to the running extension.
  fn set(&self, remote: Option<String>, accounts: Accounts) {
    *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = HostContext { remote, accounts };
  }

  /// Read a consistent snapshot of the current extension host connection.
  fn current(&self) -> (Option<String>, Accounts) {
    let context = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (context.remote.clone(), context.accounts.clone())
  }
}

impl Host for WorkspaceHost {
  /// Prepare the interactive Android SDK installer on the extension worker.
  fn setup_android_emulator(&self) -> Result<(), String> {
    crate::android_simulator::prepare_setup()
  }

  /// List configured Android virtual devices using the SDK selected by the host.
  fn android_devices(&self) -> Result<Value, String> {
    crate::android_simulator::devices(&crate::android_simulator::emulator_path())
      .map(|devices| json!(devices.into_iter().map(|name| json!({"id": name, "name": name})).collect::<Vec<_>>()))
  }

  /// Launch a configured Android virtual device after verifying it still exists.
  fn open_android_emulator(&self, name: &str) -> Result<(), String> {
    crate::android_simulator::open(&crate::android_simulator::emulator_path(), name)
  }

  /// Boot an available iOS device and open Apple's Simulator application.
  fn open_simulator(&self, id: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
      // Only a currently available device can be passed to the fixed simulator commands.
      let devices = self.simulator_devices()?;
      let device = devices
        .as_array()
        .and_then(|devices| devices.iter().find(|device| device["id"].as_str() == Some(id)))
        .ok_or("This simulator is no longer available. Refresh the device list.")?;
      // Resolve the Simulator bundle from the Xcode that supplies simctl, even if Launch Services has never registered it.
      let tool = std::process::Command::new("xcrun")
        .args(["--find", "simctl"])
        .output()
        .map_err(|error| format!("Could not locate Xcode Simulator tools: {error}"))?;
      if !tool.status.success() {
        return Err(format!("Could not locate Xcode Simulator tools: {}", String::from_utf8_lossy(&tool.stderr).trim()));
      }
      let tool_path = String::from_utf8_lossy(&tool.stdout);
      let developer = std::path::Path::new(tool_path.trim()).ancestors().nth(3).ok_or("Could not locate the active Xcode developer directory.")?;
      let device_hub = developer.join("../Applications/DeviceHub.app");
      let simulator = developer.join("Applications/Simulator.app");
      let uses_device_hub = device_hub.is_dir();
      if !uses_device_hub && !simulator.is_dir() {
        return Err("Device Hub or Simulator is missing from the active Xcode. Select a full Xcode installation and try again.".into());
      }
      if device["state"].as_str() != Some("Booted") {
        let output = std::process::Command::new("xcrun")
          .args(["simctl", "boot", id])
          .output()
          .map_err(|error| format!("Could not start the simulator: {error}"))?;
        if !output.status.success() {
          return Err(format!("Could not start the simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
        }
      }
      // Device Hub opens the selected device by URL and needs a newly booted device to be ready first.
      let mut open = std::process::Command::new("open");
      if uses_device_hub {
        if device["state"].as_str() != Some("Booted") {
          let ready = std::process::Command::new("xcrun")
            .args(["simctl", "bootstatus", id])
            .output()
            .map_err(|error| format!("Could not wait for the simulator to boot: {error}"))?;
          if !ready.status.success() {
            return Err(format!("Could not wait for the simulator to boot: {}", String::from_utf8_lossy(&ready.stderr).trim()));
          }
        }
        open.arg("-a").arg(device_hub).arg(format!("devices://device/open?id={id}"));
      } else {
        open.arg("-a").arg(simulator).args(["--args", "-CurrentDeviceUDID", id]);
      }
      let output = open.output().map_err(|error| format!("Could not open the iOS simulator: {error}"))?;
      if !output.status.success() {
        return Err(format!("Could not open the iOS simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
      }
      Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
      let _ = id;
      Err("iOS Simulator requires macOS and Xcode.".into())
    }
  }

  /// List available iOS devices through Apple's simulator tool on a background extension worker.
  fn simulator_devices(&self) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    {
      // The command and arguments are fixed by the host, not supplied by the extension.
      let output = std::process::Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "--json"])
        .output()
        .map_err(|error| format!("Could not run Xcode Simulator tools: {error}"))?;
      if !output.status.success() {
        return Err(format!("Could not list simulators: {}", String::from_utf8_lossy(&output.stderr).trim()));
      }
      let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| format!("Invalid simulator device list: {error}"))?;
      let mut devices = Vec::new();
      if let Some(runtimes) = value.get("devices").and_then(Value::as_object) {
        for (runtime, entries) in runtimes {
          if !runtime.starts_with("com.apple.CoreSimulator.SimRuntime.iOS-") {
            continue;
          }
          for device in entries.as_array().into_iter().flatten() {
            if device.get("isAvailable").and_then(Value::as_bool) != Some(true) {
              continue;
            }
            if let (Some(id), Some(name), Some(state)) =
              (device.get("udid").and_then(Value::as_str), device.get("name").and_then(Value::as_str), device.get("state").and_then(Value::as_str))
            {
              devices.push(json!({"id": id, "name": name, "state": state, "runtime": runtime}));
            }
          }
        }
      }
      Ok(Value::Array(devices))
    }
    #[cfg(not(target_os = "macos"))]
    {
      Err("iOS Simulator requires macOS and Xcode.".into())
    }
  }

  /// Resolve the open project to the repository available to the extension host.
  fn repository(&self) -> Option<Value> {
    let (remote, accounts) = self.current();
    let url = remote?;
    accounts.items.iter().find_map(|account| {
      let repository = RepoRef::for_account(account, &url)?;
      let path = ws_hosting::repository_api_path(account.provider, &repository)?;
      let provider = match account.provider {
        Provider::GitHub => "github",
        Provider::GitLab => "gitlab",
        Provider::AzureDevOps => "azure-devops",
      };
      Some(json!({"provider": provider, "owner": repository.namespace, "name": repository.name, "url": url, "path": path}))
    })
  }

  /// Route an allowed extension request through the hosting account for the project.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (remote, accounts) = self.current();
    let url = remote.ok_or("This project has no repository on a connected account.")?;
    let (connection, repository) = accounts
      .for_remote(&url, &accounts.keychain())
      .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Accounts.")?;
    ws_hosting::repository_request(&connection, &repository, method, path, body)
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

/// Asks the workspace to present the prepared Android installer in an interactive terminal.
pub(crate) struct AndroidSetupRequested;

// Let the owning workspace handle terminal placement and focus.
impl EventEmitter<AndroidSetupRequested> for ScriptView {}

/// One view of an extension: its script, the state the script keeps, and what it last drew.
pub(crate) struct ScriptView {
  /// `extension/button`, so that every element id is unique in the window.
  key: SharedString,
  /// The id of the button in the manifest, which the script is told in every event.
  button: String,
  script: Arc<Script>,
  host: Arc<WorkspaceHost>,
  window: AnyWindowHandle,
  state: Value,
  view: Option<View>,
  /// Events waiting for the script, which handles one at a time.
  queue: VecDeque<Value>,
  busy: bool,
  /// The Android device whose launch is currently running on the extension worker.
  starting_android: Option<String>,
  /// Keep the confirmed deletion alive and prevent other device mutations until it completes.
  deleting_android: Option<Task<()>>,
  /// The remote the script was last told about; `Some(None)` is a project without one.
  remote: Option<Option<String>>,
  fields: HashMap<String, Field>,
  /// What the script last put in each field, so that a field is only overwritten when the script says something new.
  supplied: HashMap<String, String>,
  _subscriptions: HashMap<String, Subscription>,
}

/// A script that has been read and has drawn its first view, before it has a place in a window.
pub(crate) struct Prepared {
  key: SharedString,
  button: String,
  script: Arc<Script>,
  host: Arc<WorkspaceHost>,
  state: Value,
  view: View,
}

impl Prepared {
  /// Compiles `source` for the button `button` of the extension `manifest` and draws its first view.
  pub fn new(manifest: &Manifest, button: &str, source: &str) -> Result<Self, String> {
    let host = Arc::new(WorkspaceHost::default());
    let script = Arc::new(Script::load(manifest, source, host.clone())?);
    let state = script.init()?;
    let view = script.view(&state)?;
    Ok(Self { key: format!("{}/{button}", manifest.id).into(), button: button.to_string(), script, host, state, view })
  }
}

impl ScriptView {
  /// Create the extension view from its prepared script and workspace context.
  pub fn new(prepared: Prepared, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut this = Self {
      key: prepared.key,
      button: prepared.button,
      script: prepared.script,
      host: prepared.host,
      window: window.window_handle(),
      view: Some(prepared.view),
      state: prepared.state,
      queue: VecDeque::new(),
      busy: false,
      starting_android: None,
      deleting_android: None,
      remote: None,
      fields: HashMap::new(),
      supplied: HashMap::new(),
      _subscriptions: HashMap::new(),
    };
    this.sync_fields(window, cx);
    this
  }

  /// The page for the main area, if the script has one right now.
  pub fn page(&self) -> Option<&Node> {
    self.view.as_ref().and_then(|view| view.page.as_ref())
  }

  /// Tells the script which repository is open (it is asked to start when that is a different one than before).
  pub fn sync(&mut self, remote: Option<String>, accounts: Accounts, cx: &mut Context<Self>) {
    self.host.set(remote.clone(), accounts);
    if self.remote.as_ref() != Some(&remote) {
      self.remote = Some(remote);
      self.dispatch(json!({"kind": "init"}), cx);
    }
  }

  /// Refresh device discovery after the interactive installer finishes.
  pub(crate) fn refresh_devices(&mut self, cx: &mut Context<Self>) {
    self.dispatch(json!({"kind": "click", "id": "refresh"}), cx);
  }

  /// Confirm permanent removal before running the SDK command.
  fn confirm_delete_android(&self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let view = cx.entity().downgrade();
    let title = SharedString::from(format!("Delete {name}?"));
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (view, name) = (view.clone(), name.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description("This permanently deletes the virtual device and its data, including installed apps and snapshots.")
        .confirm()
        .ok_text("Delete")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.delete_android(name.clone(), window, cx));
          true
        })
    });
  }

  /// Run a confirmed deletion off the interface thread and refresh device discovery on completion.
  fn delete_android(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    if self.starting_android.is_some() || self.deleting_android.is_some() {
      window.push_notification(crate::failure("Wait for the current Android device operation to finish."), cx);
      return;
    }
    let work = cx.background_executor().spawn(async move { crate::android_simulator::delete(&crate::android_simulator::emulator_path(), &name) });
    self.deleting_android = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.deleting_android = None;
        match result {
          Ok(()) => window.push_notification(Notification::info("Android device deleted."), cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        this.refresh_devices(cx);
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Sends the script an event. Typing replaces the typing that is still waiting, so a quick typist does not build a queue.
  fn dispatch(&mut self, mut event: Value, cx: &mut Context<Self>) {
    // Ignore repeated clicks on the same device while its launch is active or queued.
    if let Some(id) = android_selection(&self.key, &event) {
      if self.deleting_android.is_some()
        || self.starting_android.as_deref() == Some(id)
        || self.queue.iter().any(|event| android_selection(&self.key, event) == Some(id))
      {
        return;
      }
    }
    event["view"] = json!(self.button);
    if event.get("values").is_none() {
      event["values"] = Value::Object(self.fields.iter().map(|(id, field)| (id.clone(), json!(field.value(cx)))).collect());
    }
    if event["kind"] == "input" {
      self.queue.retain(|waiting| !(waiting["kind"] == "input" && waiting["id"] == event["id"]));
    }
    self.queue.push_back(event);
    self.pump(cx);
  }

  /// Runs the next waiting event on a background thread; its result comes back to `finish`.
  fn pump(&mut self, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    let Some(event) = self.queue.pop_front() else { return };
    self.busy = true;
    self.starting_android = android_selection(&self.key, &event).map(str::to_owned);
    cx.notify();
    let (script, state) = (self.script.clone(), self.state.clone());
    let work = cx.background_executor().spawn(async move {
      let update = script.update(&state, &event)?;
      let view = script.view(&update.state)?;
      Ok::<_, String>((update, view))
    });
    let handle = self.window;
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let Some(view) = this.upgrade() else { return };
      let _ = handle.update(cx, |_, window, cx| view.update(cx, |this, cx| this.finish(result, window, cx)));
    })
    .detach();
  }

  /// Apply a completed script update to the appropriate view.
  fn finish(&mut self, result: Result<(Update, View), String>, window: &mut Window, cx: &mut Context<Self>) {
    self.busy = false;
    self.starting_android = None;
    match result {
      Ok((update, view)) => {
        self.state = update.state;
        self.view = Some(view);
        self.sync_fields(window, cx);
        for effect in update.effects {
          match effect {
            Effect::Notify(message) => window.push_notification(Notification::info(message), cx),
            Effect::OpenUrl(url) => cx.open_url(&url),
            Effect::AndroidSetup => cx.emit(AndroidSetupRequested),
          }
        }
      }
      Err(message) => window.push_notification(crate::failure(message), cx),
    }
    cx.notify();
    self.pump(cx);
  }

  /// Synchronize visible fields, retiring their values and subscriptions when the script removes them.
  fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(view) = self.view.clone() else { return };
    let mut nodes = Vec::new();
    for root in [Some(&view.sidebar), view.page.as_ref()].into_iter().flatten() {
      root.walk(&mut |node| nodes.push(node.clone()));
    }
    let visible: HashSet<_> = nodes.iter().filter_map(|node| if let Node::Input { id, .. } = node { Some(id) } else { None }).collect();
    self.fields.retain(|id, _| visible.contains(id));
    self.supplied.retain(|id, _| visible.contains(id));
    self._subscriptions.retain(|id, _| visible.contains(id));
    for node in nodes {
      // Reconcile only input fields here; the Kit owns scroll state in the window.
      if let Node::Input { id, placeholder, value, lines, live } = node {
        if !self.fields.contains_key(&id) {
          let field = if lines > 1 {
            Field::Area(cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder.clone())))
          } else {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()));
            if live {
              let field_id = id.clone();
              let subscription = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                  let value = input.read(cx).value().to_string();
                  this.dispatch(json!({"kind": "input", "id": field_id, "value": value}), cx);
                }
              });
              self._subscriptions.insert(id.clone(), subscription);
            }
            Field::Line(input)
          };
          self.fields.insert(id.clone(), field);
        }
        if self.supplied.get(&id) != Some(&value) {
          self.supplied.insert(id.clone(), value.clone());
          match self.fields.get(&id) {
            Some(Field::Line(input)) => input.update(cx, |input, cx| input.set_value(value, window, cx)),
            Some(Field::Area(input)) => input.update(cx, |input, cx| input.set_value(value, window, cx)),
            None => {}
          }
        }
      }
    }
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

/// Identify the Simulator extension’s Android device selection events.
fn android_selection<'a>(key: &str, event: &'a Value) -> Option<&'a str> {
  event["id"].as_str().filter(|id| key == "simulator/simulator" && event["kind"] == "select" && id.starts_with("android:"))
}

/// Draws an element. Every handler sends the script an event through `view`.
fn draw(node: &Node, view: &Entity<ScriptView>, data: &ScriptView, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let send = |event: Value| {
    let view = view.clone();
    move |_: &ClickEvent, _: &mut Window, cx: &mut App| view.update(cx, |this, cx| this.dispatch(event.clone(), cx))
  };
  match node {
    Node::Column { children, gap, pad } => {
      // Bound columns that host a viewport so the toolbar stays outside the scrolling content.
      let column = v_flex()
        .w_full()
        .when(children.iter().any(|child| matches!(child, Node::Scroll { .. })), |column| column.flex_1().min_h_0())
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
      let row = h_flex().items_center().children(children.iter().map(|child| draw(child, view, data, cx)));
      let row = match gap {
        Gap::None => row,
        Gap::Small => row.gap_1p5(),
        Gap::Medium => row.gap_3(),
        Gap::Large => row.gap_4(),
      };
      row.when(*between, |row| row.justify_between()).when(*center, |row| row.justify_center()).when(*wrap, |row| row.flex_wrap()).into_any_element()
    }
    Node::Text { text, style, tone } => {
      let label = Label::new(text.clone());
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
    Node::Button { id, label, icon, style, disabled, tooltip } => {
      let button = Button::new(SharedString::from(format!("{}-{id}", data.key))).disabled(*disabled);
      let button = if label.is_empty() { button.ghost().xsmall() } else { button.small().label(label.clone()) };
      let button = match style {
        ButtonStyle::Primary => button.primary(),
        ButtonStyle::Outline if label.is_empty() => button,
        ButtonStyle::Outline => button.outline(),
        ButtonStyle::Ghost => button.ghost(),
      };
      button
        .when_some(icon.clone(), |button, icon| button.icon(Icon::empty().path(SharedString::from(icon)).size_4()))
        .when(!tooltip.is_empty(), |button| button.tooltip(tooltip.clone()))
        .on_click(send(json!({"kind": "click", "id": id})))
        .into_any_element()
    }
    Node::Input { id, .. } => match data.fields.get(id) {
      Some(Field::Line(input)) => soft_input(input, cx).bg(palette.background).into_any_element(),
      Some(Field::Area(input)) => soft_textarea(input, cx).into_any_element(),
      None => div().into_any_element(),
    },
    Node::Tabs { id, items, value } => {
      // The tabs of the Git panel: underlined, each as wide as the others.
      let ids: Vec<String> = items.iter().map(|(item, _)| item.clone()).collect();
      let (view, id) = (view.clone(), id.clone());
      TabBar::new(SharedString::from(format!("{}-{id}", data.key)))
        .underline()
        .selected_index(items.iter().position(|(item, _)| item == value).unwrap_or(0))
        .on_click(move |index: &usize, _, cx| {
          if let Some(item) = ids.get(*index) {
            let event = json!({"kind": "tab", "id": id, "value": item});
            view.update(cx, |this, cx| this.dispatch(event, cx));
          }
        })
        .children(items.iter().map(|(_, label)| Tab::new().cursor_pointer().flex_1().justify_center().label(label.clone())))
        .into_any_element()
    }
    Node::List { children } => v_flex().w_full().children(children.iter().map(|child| draw(child, view, data, cx))).into_any_element(),
    Node::Item { id, title, subtitle, icon, tone, selected } => {
      let row = h_flex()
        .id(SharedString::from(format!("{}-item-{id}", data.key)))
        .w_full()
        .gap_2p5()
        .px_3()
        .py_2()
        .items_start()
        .border_b_1()
        .border_color(row_divider(&palette))
        .cursor_pointer()
        .when(*selected || data.starting_android.as_ref() == Some(id), |row| row.bg(palette.selected))
        .hover(|row| row.bg(if *selected { palette.selected_hover } else { palette.hover }))
        .when_some(icon.clone(), |row, icon| {
          let icon = Icon::empty().path(SharedString::from(icon)).size_4();
          row.child(div().flex_none().pt_0p5().child(icon.when_some(tone_color(*tone, cx), |icon, color| icon.text_color(color))))
        })
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(title.clone()).font_weight(FontWeight::SEMIBOLD).truncate())
            // Keep launch feedback on the selected row until the host finishes checking Android boot.
            .when(data.starting_android.as_ref() == Some(id), |column| {
              column.child(
                h_flex()
                  .gap_1p5()
                  .items_center()
                  .child(Spinner::new().xsmall())
                  .child(Label::new("Starting…").text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
              )
            })
            .when(data.starting_android.as_ref() != Some(id) && !subtitle.is_empty(), |column| {
              column.child(Label::new(subtitle.clone()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate())
            }),
        )
        .on_click(send(json!({"kind": "select", "id": id})));
      // Add the destructive command only to Android rows in the Simulator panel.
      if let Some(name) = id.strip_prefix("android:").filter(|_| data.key.as_ref() == "simulator/simulator") {
        let view = view.downgrade();
        let name = name.to_owned();
        let busy = data.starting_android.is_some() || data.deleting_android.is_some();
        row
          .context_menu(move |menu, _, _| {
            let (view, name) = (view.clone(), name.clone());
            menu.item(PopupMenuItem::new("Delete Device…").icon(Icon::empty().path("icons/trash-2.svg")).disabled(busy).on_click(
              move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.confirm_delete_android(name.clone(), window, cx));
              },
            ))
          })
          .into_any_element()
      } else {
        row.into_any_element()
      }
    }
    Node::Spinner { text } => h_flex()
      .gap_2()
      .p_3()
      .items_center()
      .child(Spinner::new().small())
      .child(Label::new(text.clone()).text_color(palette.text_secondary))
      .into_any_element(),
    Node::Empty { title, description, icon } => Empty::new()
      .w_full()
      .py_8()
      .child(
        EmptyHeader::new()
          .when(!icon.is_empty(), |header| {
            header.media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path(SharedString::from(icon.clone()))))
          })
          .title(EmptyTitle::new().child(title.clone()))
          .when(!description.is_empty(), |header| header.description(EmptyDescription::new().child(description.clone()))),
      )
      .into_any_element(),
    // Let the Kit measure overflow and keep the scroll position under the extension's stable view ID.
    Node::Scroll { id, children } => v_flex()
      .w_full()
      .flex_1()
      .min_h_0()
      .bg(palette.background)
      .children(children.iter().map(|child| draw(child, view, data, cx)))
      .overflow_y_scrollbar()
      .id(SharedString::from(format!("{}-scroll-{id}", data.key)))
      .into_any_element(),
    Node::Divider => div().w_full().h_px().flex_none().bg(palette.border).into_any_element(),
  }
}

impl Render for ScriptView {
  /// Render the extension's sidebar with the controls permitted by its view model.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity();
    let palette = colors(cx);
    let content = match &self.view {
      Some(rendered) => draw(&rendered.sidebar, &view, self, cx),
      None => Label::new("Nothing to show.").text_color(cx.theme().muted_foreground).p_3().into_any_element(),
    };
    v_flex().size_full().text_size(FONT_SIZE).child(content).when(self.busy, |column| {
      column.child(
        h_flex()
          .flex_none()
          .gap_2()
          .px_3()
          .py_1p5()
          .items_center()
          .border_t_1()
          .border_color(palette.border)
          .child(Spinner::new().xsmall())
          .child(Label::new("Working…").text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      )
    })
  }
}

/// The page of a view, in the main area.
pub(crate) struct ScriptPage {
  view: Entity<ScriptView>,
  _observer: Subscription,
}

impl ScriptPage {
  /// Observe the scripted sidebar state for updates to the main page.
  pub fn new(view: Entity<ScriptView>, cx: &mut Context<Self>) -> Self {
    let observer = cx.observe(&view, |_, _, cx| cx.notify());
    Self { view, _observer: observer }
  }
}

impl Render for ScriptPage {
  /// Render the extension's contribution to the workspace main area.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let data = self.view.read(cx);
    let palette = colors(cx);
    let content = match data.page() {
      Some(page) => draw(page, &self.view, data, cx),
      None => Empty::new().size_full().child(EmptyHeader::new().title(EmptyTitle::new().child("Nothing selected"))).into_any_element(),
    };
    v_flex().size_full().bg(palette.background).text_size(FONT_SIZE).child(content)
  }
}
