//! The views of extensions that have their own code. An extension's script (see `ws-extensions`) keeps a state, reacts to events and
//! returns what to show as plain elements; this file runs it off the interface thread and draws those elements with the app's own
//! components, in the sidebar and the main area. The script never touches the interface, so an extension that is switched off or
//! removed simply has no view any more.

use crate::{
  components::{icon_tile, section_heading, soft_input, soft_textarea, CenteredModal as _},
  native_extensions::{NativeExtension, RowAction},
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
  path::PathBuf,
  sync::{Arc, Mutex},
};
use ws_extensions::{ButtonStyle, Effect, Gap, Host, Manifest, Node, Script, TextStyle, Tone, Update, View};
use ws_hosting::{Accounts, Provider, RepoRef};

/// What the host of a script knows: the open project, its remote, the accounts that can serve it, and where scripts keep data.
#[derive(Default)]
struct HostContext {
  remote: Option<String>,
  accounts: Accounts,
  project: Option<PathBuf>,
  data_root: Option<PathBuf>,
}

/// Where a view sits: what the app tells a script about the open project (see [`ScriptView::sync`]).
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Place {
  /// The project's remote, when it has one.
  pub remote: Option<String>,
  /// The project's folder.
  pub project: Option<PathBuf>,
  /// The folder under which extensions keep their data, for the profile of the window.
  pub data_root: Option<PathBuf>,
}

/// The app's side of what a script may ask for (see [`Host`]): the open project's repository, requests to it with the user's account,
/// and the one document the script keeps for the project.
struct WorkspaceHost {
  /// The extension the script belongs to; it names the folder of its data.
  extension: String,
  context: Mutex<HostContext>,
}

impl WorkspaceHost {
  /// A host for the script of `extension`, which knows no project yet.
  fn new(extension: &str) -> Self {
    Self { extension: extension.to_string(), context: Mutex::default() }
  }

  /// Update the project, remote and accounts exposed to the running extension.
  fn set(&self, place: &Place, accounts: Accounts) {
    *self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
      HostContext { remote: place.remote.clone(), accounts, project: place.project.clone(), data_root: place.data_root.clone() };
  }

  /// Read a consistent snapshot of the current extension host connection.
  fn current(&self) -> (Option<String>, Accounts) {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (context.remote.clone(), context.accounts.clone())
  }

  /// The file the script keeps its document in for the open project.
  fn data_file(&self) -> Result<PathBuf, String> {
    let context = self.context.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match (&context.data_root, &context.project) {
      (Some(root), Some(project)) => Ok(ws_extensions::data_file(root, &self.extension, project)),
      _ => Err("Open a project to keep data for it.".into()),
    }
  }
}

impl Host for WorkspaceHost {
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

  /// Read the document saved for the open project.
  fn load_data(&self) -> Result<Option<Value>, String> {
    ws_extensions::read_data(&self.data_file()?)
  }

  /// Replace the document saved for the open project.
  fn save_data(&self, value: Value) -> Result<(), String> {
    ws_extensions::write_data(&self.data_file()?, &value)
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
  /// The matched native companion, if the installed extension has one.
  native: Option<&'static NativeExtension>,
  /// A row whose selection is still running on the extension worker.
  pending_row: Option<String>,
  /// Prevent concurrent native row actions while a confirmed operation is running.
  native_task: Option<Task<()>>,
  /// Where the script was last told it is; it is asked to start again when that changes.
  place: Option<Place>,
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
  native: Option<&'static NativeExtension>,
  state: Value,
  view: View,
}

impl Prepared {
  /// Compiles `source` for the button `button` of the extension `manifest` and draws its first view.
  pub fn new(manifest: &Manifest, button: &str, source: &str) -> Result<Self, String> {
    let host = Arc::new(WorkspaceHost::new(&manifest.id));
    let native = crate::native_extensions::find(manifest);
    let script = Arc::new(Script::load_with(manifest, source, host.clone(), |bindings| {
      if let Some(native) = native {
        (native.register)(bindings);
      }
    })?);
    let state = script.init()?;
    let view = script.view(&state)?;
    Ok(Self { key: format!("{}/{button}", manifest.id).into(), button: button.to_string(), script, host, native, state, view })
  }
}

/// What a view asks of the workspace that holds it.
pub(crate) enum ScriptViewEvent {
  /// The script asked for the Accounts page of the Settings.
  OpenAccounts,
}

impl EventEmitter<ScriptViewEvent> for ScriptView {}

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
      native: prepared.native,
      pending_row: None,
      native_task: None,
      place: None,
      fields: HashMap::new(),
      supplied: HashMap::new(),
      _subscriptions: HashMap::new(),
    };
    this.sync_fields(window, cx);
    this
  }

  /// The number the script wants on its activity button, read from `badge` in its state; `None` when it reports none.
  pub fn badge(&self) -> Option<usize> {
    self.state.get("badge").and_then(Value::as_u64).map(|count| count as usize)
  }

  /// The page for the main area, if the script has one right now.
  pub fn page(&self) -> Option<&Node> {
    self.view.as_ref().and_then(|view| view.page.as_ref())
  }

  /// Tells the script which project and repository are open (it is asked to start when that is a different place than before).
  pub fn sync(&mut self, place: Place, accounts: Accounts, cx: &mut Context<Self>) {
    self.host.set(&place, accounts);
    if self.place.as_ref() != Some(&place) {
      self.place = Some(place);
      self.send_event(json!({"kind": "init"}), cx);
    }
  }

  /// Confirm a destructive action supplied by a trusted native companion.
  fn confirm_row_action(&self, action: RowAction, window: &mut Window, cx: &mut Context<Self>) {
    let view = cx.entity().downgrade();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (view, action) = (view.clone(), action.clone());
      alert
        .centered_modal()
        .title(action.title.clone())
        .description(action.description)
        .confirm()
        .ok_text(action.confirm)
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.run_row_action(action.clone(), window, cx));
          true
        })
    });
  }

  /// Run a confirmed companion action off the interface thread and send its follow-up event.
  fn run_row_action(&mut self, action: RowAction, window: &mut Window, cx: &mut Context<Self>) {
    if self.pending_row.is_some() || self.native_task.is_some() {
      window.push_notification(crate::failure("Wait for the current extension operation to finish."), cx);
      return;
    }
    let target = action.target;
    let run = action.run;
    let work = cx.background_executor().spawn(async move { run(&target) });
    self.native_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.native_task = None;
        match result {
          Ok(()) => window.push_notification(Notification::info(action.success), cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        this.send_event(action.refresh, cx);
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Identify selection events that request companion-provided pending feedback.
  fn tracked_row<'a>(&self, event: &'a Value) -> Option<&'a str> {
    let id = event["id"].as_str()?;
    (event["kind"] == "select" && (self.native?.pending_label)(id).is_some()).then_some(id)
  }

  /// Send an event to the script, coalescing repeated typing and tracked row clicks.
  pub(crate) fn send_event(&mut self, mut event: Value, cx: &mut Context<Self>) {
    // A tracked selection must not race a confirmed native action or duplicate its own queued work.
    if let Some(id) = self.tracked_row(&event) {
      if self.native_task.is_some() || self.pending_row.as_deref() == Some(id) || self.queue.iter().any(|event| self.tracked_row(event) == Some(id)) {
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
    self.pending_row = self.tracked_row(&event).map(str::to_owned);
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
    self.pending_row = None;
    match result {
      Ok((update, view)) => {
        self.state = update.state;
        self.view = Some(view);
        self.sync_fields(window, cx);
        for effect in update.effects {
          match effect {
            Effect::Notify(message) => window.push_notification(Notification::info(message), cx),
            Effect::OpenUrl(url) => cx.open_url(&url),
            // The view does not own the Settings window, so it tells the workspace that holds it.
            Effect::OpenAccounts => cx.emit(ScriptViewEvent::OpenAccounts),
            Effect::Native(effect) => {
              if let Some(native) = self.native {
                (native.present)(&effect, cx.entity(), window, cx);
              }
            }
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
      if let Node::Input { id, placeholder, value, lines, live, .. } = node {
        if !self.fields.contains_key(&id) {
          let field = if lines > 1 {
            let area = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder.clone()));
            // A live text area tells the script at every change, as a live line does; the editor of a note saves from it.
            if live {
              let field_id = id.clone();
              let subscription = cx.subscribe(&area, move |this, area, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                  let value = area.read(cx).value().to_string();
                  this.send_event(json!({"kind": "input", "id": field_id, "value": value}), cx);
                }
              });
              self._subscriptions.insert(id.clone(), subscription);
            }
            Field::Area(area)
          } else {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()));
            if live {
              let field_id = id.clone();
              let subscription = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                  let value = input.read(cx).value().to_string();
                  this.send_event(json!({"kind": "input", "id": field_id, "value": value}), cx);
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

/// Draw a script element and attach any matching trusted native row action.
fn draw(node: &Node, view: &Entity<ScriptView>, data: &ScriptView, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let send = |event: Value| {
    let view = view.clone();
    move |_: &ClickEvent, _: &mut Window, cx: &mut App| view.update(cx, |this, cx| this.send_event(event.clone(), cx))
  };
  match node {
    Node::Column { children, gap, pad } => {
      // Bound columns that host a viewport so the toolbar stays outside the scrolling content.
      let column = v_flex()
        .w_full()
        .when(children.iter().any(|child| matches!(child, Node::Scroll { .. } | Node::Input { fill: true, .. })), |column| column.flex_1().min_h_0())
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
    Node::Heading { text, count } => section_heading(text.clone(), (!count.is_empty()).then(|| count.clone().into()), &palette).into_any_element(),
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
    Node::Input { id, fill, .. } => match data.fields.get(id) {
      Some(Field::Line(input)) => soft_input(input, cx).bg(palette.background).into_any_element(),
      // A filling field takes the height its column has left; any other keeps the height of the field.
      Some(Field::Area(input)) if *fill => soft_textarea(input, cx).flex_1().min_h_0().into_any_element(),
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
            view.update(cx, |this, cx| this.send_event(event, cx));
          }
        })
        .children(items.iter().map(|(_, label)| Tab::new().cursor_pointer().flex_1().justify_center().label(label.clone())))
        .into_any_element()
    }
    Node::List { children } => v_flex().w_full().children(children.iter().map(|child| draw(child, view, data, cx))).into_any_element(),
    Node::Item { id, title, subtitle, icon, tone, selected } => {
      // Render pending text and any context action supplied by the matched native companion.
      let pending = (data.pending_row.as_ref() == Some(id)).then(|| data.native.and_then(|native| (native.pending_label)(id))).flatten();
      let row = h_flex()
        .id(SharedString::from(format!("{}-item-{id}", data.key)))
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
            // Keep launch feedback on the selected row until the host finishes checking Android boot.
            .when_some(pending, |column, label| {
              column.child(
                h_flex()
                  .gap_1p5()
                  .items_center()
                  .child(Spinner::new().xsmall())
                  .child(Label::new(label).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
              )
            })
            .when(pending.is_none() && !subtitle.is_empty(), |column| {
              column.child(Label::new(subtitle.clone()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate())
            }),
        )
        .on_click(send(json!({"kind": "select", "id": id})));
      if let Some(action) = data.native.and_then(|native| (native.row_action)(id, title)) {
        let view = view.downgrade();
        let busy = data.pending_row.is_some() || data.native_task.is_some();
        row
          .context_menu(move |menu, _, _| {
            let (view, action) = (view.clone(), action.clone());
            menu.item(PopupMenuItem::new(action.label).icon(Icon::empty().path(action.icon)).disabled(busy).on_click(move |_, window, cx| {
              let _ = view.update(cx, |this, cx| this.confirm_row_action(action.clone(), window, cx));
            }))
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
