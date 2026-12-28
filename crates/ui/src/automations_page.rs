//! The Automations page of the rail: the profile's automations in a list and, beside it, the chosen one's runs or the editor that
//! writes one, by hand or from a ready-made task.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Assistant},
  components::{icon_tile, soft_input, soft_textarea, CenteredModal as _},
  settings::{SettingsModel, Store},
  theme::{colors, Colors, FONT_SIZE, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{InputState, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    tab::{Tab, TabBar},
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  *,
};
use jiff::{tz::TimeZone, Timestamp};
use serde::Deserialize;
use std::{
  path::PathBuf,
  time::{SystemTime, UNIX_EPOCH},
};
use ws_storage::{Automation, Every, RunOutcome, Schedule};

/// The ready-made automations, kept as data so that they change without code.
const TEMPLATES: &str = include_str!("../assets/automations.json");

/// The days a weekly automation can run on, Monday first.
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// One ready-made automation.
#[derive(Clone, Deserialize)]
pub(crate) struct Template {
  pub(crate) name: String,
  pub(crate) every: Every,
  pub(crate) prompt: String,
  /// The asset path of the icon its card shows.
  pub(crate) icon: String,
}

/// Reads the ready-made automations.
pub(crate) fn templates() -> Vec<Template> {
  serde_json::from_str(TEMPLATES).expect("the built-in automations are valid")
}

/// The time now, since the epoch.
fn since_epoch() -> std::time::Duration {
  SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// A moment on the computer's clock.
fn local(seconds: u64) -> Option<jiff::ZonedDateTime> {
  Some(Timestamp::from_second(i64::try_from(seconds).ok()?).ok()?.to_zoned_datetime(TimeZone::system()))
}

/// When an automation runs next, or why it does not.
fn next_run_label(automation: &Automation) -> String {
  if automation.completed {
    return tr("commonCompleted").into();
  }
  if !automation.enabled {
    return tr("automationsPagePaused").into();
  }
  let now = since_epoch().as_secs();
  if automation.due(now) {
    return tr("automationsPageDueNow").into();
  }
  let (Some(next), Some(today)) = (local(automation.next_run()), local(now)) else { return String::new() };
  let time = next.strftime("%H:%M");
  if next.date() == today.date() {
    trf("autoTodayTime", &[&time])
  } else if today.date().tomorrow().is_ok_and(|tomorrow| tomorrow == next.date()) {
    trf("autoTomorrowTime", &[&time])
  } else {
    format!("{} {time}", next.strftime("%a %-d %b"))
  }
}

/// How often it runs, in words.
fn schedule_label(automation: &Automation) -> &'static str {
  if automation.once {
    tr("automationsPageOnce")
  } else {
    automation.every.label()
  }
}

/// The agents that can run without anybody at a terminal: those that talk as a chat.
pub(crate) fn chat_agents(store: &Store, cx: &App) -> Vec<Assistant> {
  enabled(&store.preferences(cx).agents).into_iter().filter(|assistant| !assistant.chat.is_empty()).collect()
}

/// A bordered field with an icon that opens a menu of choices, each a value and the words shown for it. The chosen one is ticked.
fn choice_button<T: Clone + PartialEq + 'static>(
  id: &'static str,
  icon: &'static str,
  choices: Vec<(T, SharedString)>,
  current: T,
  choose: impl Fn(T, &mut App) + Clone + 'static,
) -> impl IntoElement {
  let label = choices.iter().find(|(value, _)| *value == current).map(|(_, label)| label.clone()).unwrap_or_default();
  Button::new(id).small().outline().w_full().icon(Icon::empty().path(icon)).label(label).dropdown_caret(true).native_dropdown_menu(
    move |mut menu, _, _| {
      for (value, label) in &choices {
        let (choose, value, checked) = (choose.clone(), value.clone(), *value == current);
        menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(move |_, _, cx| choose(value.clone(), cx)));
      }
      menu
    },
  )
}

/// A control under the words that say what it is for.
fn field(title: &'static str, control: impl IntoElement) -> Div {
  v_flex().gap_1().min_w_0().child(Label::new(title).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD)).child(control)
}

/// A titled group of the editor's controls inside one bordered box.
fn section(title: &'static str, palette: &Colors, content: impl IntoElement) -> Div {
  v_flex()
    .gap_2()
    .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
    .child(div().p_4().rounded_lg().border_1().border_color(palette.border).child(content))
}

/// Tells the page that the editor is finished with.
enum FormEvent {
  /// The written automation was kept; this is its id.
  Saved(String),
  /// The draft is to be thrown away.
  Cancelled,
}

/// The editor on the page: the automation being written.
struct AutomationForm {
  store: Store,
  /// The automation being changed; a new one has none.
  original: Option<Automation>,
  projects: Vec<(PathBuf, String)>,
  name: Entity<InputState>,
  prompt: Entity<TextareaState>,
  time: Entity<InputState>,
  project: PathBuf,
  agent: String,
  repeat: bool,
  every: Every,
  weekday: i8,
  model: String,
  effort: String,
  same_conversation: bool,
  /// Redraws the form as the fields are typed in, which the next run and the save button follow.
  _subscriptions: Vec<Subscription>,
}

// The page listens for the end of the editing.
impl EventEmitter<FormEvent> for AutomationForm {}

impl AutomationForm {
  /// Applies a change made by one of the controls and draws it.
  fn setter<T: 'static>(cx: &mut Context<Self>, set: impl Fn(&mut Self, T) + Clone + 'static) -> impl Fn(T, &mut App) + Clone + 'static {
    let form = cx.entity();
    move |value, cx| {
      form.update(cx, |this, cx| {
        set(this, value);
        cx.notify();
      })
    }
  }

  /// The time written, as hours and minutes of the day.
  fn written_time(&self, cx: &App) -> Option<(i8, i8)> {
    let text = self.time.read(cx).value();
    let (hour, minute) = text.trim().split_once(':')?;
    let (hour, minute) = (hour.parse::<i8>().ok()?, minute.parse::<i8>().ok()?);
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour, minute))
  }

  /// Fills the name, the instructions and the frequency from a ready-made task.
  fn apply(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
    self.name.update(cx, |name, cx| name.set_value(tr(&template.name).to_string(), window, cx));
    self.prompt.update(cx, |prompt, cx| prompt.set_value(template.prompt, window, cx));
    (self.repeat, self.every) = (true, template.every);
    cx.notify();
  }

  /// The automation with the written schedule, or why the schedule cannot be used. The preview of the next run and saving both
  /// go through here, so that what is shown is what gets kept.
  fn scheduled(&self, cx: &App) -> Result<Automation, &'static str> {
    let now = since_epoch();
    let every = if self.repeat { self.every } else { Every::Day };
    let mut automation = self.original.clone().unwrap_or_else(|| Automation { id: now.as_nanos().to_string(), enabled: true, ..Default::default() });
    // An hourly one counts from now and has no time to write.
    let written = self.written_time(cx);
    if written.is_none() && !(self.repeat && every == Every::Hour) {
      return Err(tr("autoWriteTimeHours"));
    }
    let (hour, minute) = written.unwrap_or_default();
    let schedule = Schedule { once: !self.repeat, every, hour, minute, weekday: self.weekday, zone: automation.zone.clone() };
    // The schedule starts over only when it was changed; an edit of the words leaves the next run where it was.
    automation.set_schedule(now.as_secs(), &schedule).map_err(|_| tr("autoWorkOutFirstFailed"))?;
    Ok(automation)
  }

  /// What still keeps the automation from being saved, if anything.
  fn missing(&self, cx: &App) -> Option<&'static str> {
    let blank = |text: SharedString| text.trim().is_empty();
    if blank(self.name.read(cx).value()) || blank(self.prompt.read(cx).value()) {
      return Some(tr("autoGiveAutomationName"));
    }
    self.scheduled(cx).err()
  }

  /// The ready-made tasks as cards. They are offered only while the instructions are empty or still a task's own words, so that
  /// a click never replaces something the user wrote.
  fn render_templates(&self, palette: &Colors, cx: &mut Context<Self>) -> Option<Div> {
    let written = self.prompt.read(cx).value();
    let templates = templates();
    if !written.is_empty() && !templates.iter().any(|template| template.prompt == written.as_ref()) {
      return None;
    }
    let cards = templates.into_iter().map(|template| {
      let chosen = template.prompt == written.as_ref();
      let words = v_flex()
        .min_w_0()
        .items_start()
        .child(div().w_full().truncate().child(tr(&template.name).to_string()))
        .child(div().w_full().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr(template.every.label())));
      Button::new(SharedString::from(format!("automation-template-{}", template.name)))
        .outline()
        .selected(chosen)
        .h_auto()
        .p_2()
        .justify_start()
        .accessibility_label(tr(&template.name).to_string())
        .child(h_flex().w_full().gap_2().items_center().child(icon_tile(template.icon.clone(), None, palette)).child(words))
        .on_click(cx.listener(move |this, _, window, cx| this.apply(template.clone(), window, cx)))
    });
    Some(field(tr("autoStartTemplate"), div().grid().grid_cols(3).gap_2().children(cards)))
  }

  /// How often, then the day and the time where they mean something for that choice, then when that makes it run next.
  fn render_schedule(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let track = crate::theme::raised(palette.surface_alt, cx);
    // A single run comes first and stands for no period; the three periods follow in their own order.
    let chosen = Every::ALL.iter().position(|every| self.repeat && *every == self.every).map_or(0, |at| at + 1);
    let often = TabBar::new("automation-every")
      .segmented()
      .bg(track)
      .selected_index(chosen)
      .on_click(cx.listener(|this, at: &usize, _, cx| {
        let every = at.checked_sub(1).and_then(|at| Every::ALL.get(at).copied());
        this.repeat = every.is_some();
        this.every = every.unwrap_or(this.every);
        cx.notify();
      }))
      .children(
        std::iter::once("automationsPageOnce")
          .chain(Every::ALL.into_iter().map(Every::label))
          .map(|label| Tab::new().cursor_pointer().label(tr(label))),
      );
    let weekdays = (self.repeat && self.every == Every::Week).then(|| {
      TabBar::new("automation-weekday")
        .segmented()
        .bg(track)
        .selected_index(usize::try_from(self.weekday).unwrap_or_default())
        .on_click(cx.listener(|this, at: &usize, _, cx| {
          this.weekday = i8::try_from(*at).unwrap_or_default();
          cx.notify();
        }))
        .children(WEEKDAYS.map(|day| Tab::new().cursor_pointer().label(tr(day))))
    });
    let time = (!self.repeat || self.every != Every::Hour).then(|| div().w_20().flex_none().child(soft_input(&self.time, cx).small()));
    let next = match self.scheduled(cx) {
      Ok(automation) => {
        let mut said = next_run_label(&automation);
        if automation.enabled {
          said = trf("autoNextRun", &[&said]);
        }
        // A schedule meant in another zone says which.
        if !automation.zone.is_empty() {
          said = format!("{said} · {}", automation.zone);
        }
        Label::new(said).text_color(palette.text_secondary)
      }
      Err(reason) => Label::new(reason).text_color(cx.theme().danger),
    };
    v_flex()
      .gap_3()
      .items_start()
      .child(often)
      .children(weekdays)
      .child(h_flex().gap_2().items_center().children(time).child(next.text_size(FONT_SIZE_SM)))
  }

  /// Keeps the written automation and leaves the editor.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(reason) = self.missing(cx) {
      window.push_notification(crate::failure(reason), cx);
      return;
    }
    let mut automation = match self.scheduled(cx) {
      Ok(automation) => automation,
      Err(reason) => {
        window.push_notification(crate::failure(reason), cx);
        return;
      }
    };
    automation.name = self.name.read(cx).value().trim().to_string();
    automation.prompt = self.prompt.read(cx).value().trim().to_string();
    automation.project = self.project.clone();
    automation.agent = self.agent.clone();
    automation.model = self.model.clone();
    automation.effort = self.effort.clone();
    automation.same_conversation = self.repeat && self.same_conversation;
    let id = automation.id.clone();
    update_agents(&self.store, cx, |agents| match agents.automations.iter_mut().find(|other| other.id == automation.id) {
      // Runs may have started or ended while the form was open: the history is the saved one, and an edit calls off a waiting retry.
      Some(other) => *other = Automation { runs: std::mem::take(&mut other.runs), retry_at: 0, ..automation },
      None => agents.automations.push(automation),
    });
    cx.emit(FormEvent::Saved(id));
  }
}

// Draw the editor: its title and buttons stay on top, and below them the fields in the order they are filled in.
impl Render for AutomationForm {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let agents = chat_agents(&self.store, cx);
    let projects = self.projects.iter().map(|(path, name)| (path.clone(), name.clone().into())).collect();
    let set_project = Self::setter(cx, |this, value| this.project = value);
    let project = choice_button("automation-project", "icons/folder.svg", projects, self.project.clone(), set_project);
    let names = agents.iter().map(|assistant| (assistant.id.clone(), assistant.name.clone().into())).collect();
    // Another agent has other models, so its choices start over.
    let set_agent = Self::setter(cx, |this, value| (this.agent, this.model, this.effort) = (value, String::new(), String::new()));
    let agent = choice_button("automation-agent", "icons/bot.svg", names, self.agent.clone(), set_agent);
    let chosen = agents.iter().find(|assistant| assistant.id == self.agent);
    // The empty value keeps what new conversations ask for, and says which of the two it stands for.
    let choices = |usual: &str, list: Option<&Vec<crate::assistants::Choice>>| {
      std::iter::once((String::new(), SharedString::from(tr(usual))))
        .chain(list.into_iter().flatten().map(|choice| (choice.name.clone(), tr(choice.title.as_ref().unwrap_or(&choice.name)).to_string().into())))
        .collect::<Vec<_>>()
    };
    let set_model = Self::setter(cx, |this, value| this.model = value);
    let models = choices("Default model", chosen.map(|assistant| &assistant.models));
    let model = choice_button("automation-model", "icons/box.svg", models, self.model.clone(), set_model);
    let set_effort = Self::setter(cx, |this, value| this.effort = value);
    let efforts = choices("Default reasoning", chosen.map(|assistant| &assistant.efforts));
    let effort = choice_button("automation-effort", "icons/brain.svg", efforts, self.effort.clone(), set_effort);
    let title = if self.original.is_some() { tr("autoEditAutomation") } else { tr("autoNewAutomation") };
    // A saved automation already has its task, so the ready-made ones are only for a new one.
    let templates = if self.original.is_none() { self.render_templates(&palette, cx) } else { None };
    let runner = v_flex()
      .gap_2()
      .child(h_flex().gap_2().child(field(tr("projectModalProject"), project).flex_1()).child(field(tr("toolStepsAgent"), agent).flex_1()))
      .child(h_flex().gap_2().child(field(tr("commonModel"), model).flex_1()).child(field(tr("autoReasoning"), effort).flex_1()));
    // Only a repeating automation has earlier runs to go on from.
    let same = self.repeat.then(|| {
      let set = Self::setter(cx, |this, value| this.same_conversation = value);
      v_flex()
        .gap_1()
        .child(
          Checkbox::new("automation-same").label(tr("autoKeepOne")).checked(self.same_conversation).on_click(move |value, _, cx| set(*value, cx)),
        )
        .child(div().pl_6().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("autoKeepOneHint")))
    });
    let missing = self.missing(cx);
    let save = if self.original.is_some() { tr("commonSave") } else { tr("automationsPageCreate") };
    // What is still missing is said beside the button it disables.
    let header = h_flex()
      .flex_none()
      .gap_2()
      .px_4()
      .py_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(div().flex_none().text_lg().font_weight(FontWeight::SEMIBOLD).child(title))
      .child(div().flex_1().min_w_0().truncate().text_right().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).children(missing))
      .child(
        Button::new("automation-cancel")
          .small()
          .outline()
          .label(tr("commonCancel"))
          .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancelled))),
      )
      .child(
        Button::new("automation-save")
          .small()
          .primary()
          .label(save)
          .disabled(missing.is_some())
          .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
      );
    let task = v_flex()
      .gap_3()
      .child(field(tr("commonName"), soft_input(&self.name, cx)))
      .child(field(tr("autoInstructions"), soft_textarea(&self.prompt, cx).h(rems(12.))));
    let schedule = v_flex().gap_3().child(self.render_schedule(cx)).children(same);
    // A column of readable width in the middle of the page, which alone scrolls under the header.
    let fields = v_flex().w_full().max_w(rems(48.)).mx_auto().p_6().gap_6().children(templates).child(section(tr("commonTask"), &palette, task));
    let fields = fields.child(section(tr("toolStepsAgent"), &palette, runner)).child(section(tr("backupPageSchedule"), &palette, schedule));
    v_flex().size_full().text_size(FONT_SIZE).child(header).child(div().id("automation-fields").flex_1().min_h_0().overflow_y_scroll().child(fields))
  }
}

/// The content of the page.
pub(crate) struct AutomationsPage {
  store: Store,
  workspace: WeakEntity<Workspace>,
  /// The id of the automation whose runs are shown; none, or one that was deleted, shows the introduction.
  selected: Option<String>,
  /// The automation being written, with the listener for its end. It is kept while the page shows something else, so that a
  /// look at another automation does not lose what was typed.
  draft: Option<(Entity<AutomationForm>, Subscription)>,
  /// The draft takes the place of the chosen automation.
  writing: bool,
  /// Keeps the keyboard on the page once the editor, which had it, is gone.
  focus: FocusHandle,
  _subscriptions: Vec<Subscription>,
}

impl AutomationsPage {
  /// Makes the page. It redraws when the settings change, as when a run was started or another window edited the list.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
    let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
    Self { store: Store(model), workspace, selected: None, draft: None, writing: false, focus: cx.focus_handle(), _subscriptions: subscriptions }
  }

  /// The projects automations can work in.
  fn projects(&self, cx: &App) -> Vec<(PathBuf, String)> {
    self.workspace.upgrade().map(|workspace| workspace.read(cx).automation_projects()).unwrap_or_default()
  }

  /// The project a new automation starts in: the open one, else the first listed.
  fn default_project(&self, projects: &[(PathBuf, String)], cx: &App) -> Option<PathBuf> {
    let open = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).active_project());
    open.filter(|path| projects.iter().any(|(listed, _)| listed == path)).or_else(|| projects.first().map(|(path, _)| path.clone()))
  }

  /// The project and the agent a new automation starts with; without both there is nothing to write one for.
  fn defaults(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<(PathBuf, String)> {
    let project = self.default_project(&self.projects(cx), cx);
    let agents = chat_agents(&self.store, cx);
    let preferred = self.store.preferences(cx).agents.default_agent;
    let agent = agents.iter().find(|assistant| assistant.id == preferred).or_else(|| agents.first()).map(|assistant| assistant.id.clone());
    let defaults = project.zip(agent);
    if defaults.is_none() {
      window.push_notification(crate::failure(tr("autoAddProjectTurn")), cx);
    }
    defaults
  }

  /// Shows the editor for a new automation, or for changing a saved one.
  fn edit(&mut self, original: Option<Automation>, window: &mut Window, cx: &mut Context<Self>) {
    // A draft of the same automation is taken up where it was left.
    let wanted = original.as_ref().map(|automation| &automation.id);
    if let Some((form, _)) = self.draft.as_ref().filter(|(form, _)| form.read(cx).original.as_ref().map(|saved| &saved.id) == wanted) {
      let (form, projects) = (form.clone(), self.projects(cx));
      // Projects may have been added or removed since the draft was started.
      form.update(cx, |form, _| form.projects = projects);
      self.writing = true;
      cx.notify();
      return;
    }
    let (project, agent) = match &original {
      Some(automation) => (automation.project.clone(), automation.agent.clone()),
      None => match self.defaults(window, cx) {
        Some(defaults) => defaults,
        None => return,
      },
    };
    let saved = original.clone().unwrap_or_default();
    // The time and the day shown are those of the next run, on the clock of the automation's zone.
    let next = original.as_ref().and_then(Automation::wall);
    let time = next.map_or_else(|| "09:00".to_string(), |(hour, minute, _)| format!("{hour:02}:{minute:02}"));
    let weekday = next.map_or(0, |(.., day)| day);
    let projects = self.projects(cx);
    let store = self.store.clone();
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("autoAutomationTitle")).default_value(saved.name.clone()));
    let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("autoShouldAgentEach")).default_value(saved.prompt.clone()));
    let time = cx.new(|cx| InputState::new(window, cx).placeholder("09:00").default_value(time));
    let focused = name.clone();
    let form = cx.new(|cx| AutomationForm {
      _subscriptions: vec![
        cx.observe(&name, |_, _, cx| cx.notify()),
        cx.observe(&prompt, |_, _, cx| cx.notify()),
        cx.observe(&time, |_, _, cx| cx.notify()),
      ],
      store,
      projects,
      name,
      prompt,
      time,
      project,
      agent,
      repeat: !saved.once,
      every: saved.every,
      weekday,
      model: saved.model.clone(),
      effort: saved.effort.clone(),
      same_conversation: saved.same_conversation,
      original,
    });
    let ended = cx.subscribe_in(&form, window, |this, _, event: &FormEvent, window, cx| {
      // What was just saved is what gets shown.
      if let FormEvent::Saved(id) = event {
        this.selected = Some(id.clone());
      }
      (this.draft, this.writing) = (None, false);
      this.focus.focus(window, cx);
      cx.notify();
    });
    (self.draft, self.writing) = (Some((form, ended)), true);
    cx.notify();
    // Deferred, so that the editor is on the screen before the name asks for the keyboard.
    window.defer(cx, move |window, cx| focused.update(cx, |name, cx| name.focus(window, cx)));
  }

  /// Starts a run and shows its conversation.
  fn run(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = self.workspace.clone();
    // Deferred, because showing the conversation takes this page off the screen.
    window.defer(cx, move |window, cx| {
      let _ = workspace.update(cx, |workspace, cx| workspace.run_automation_now(automation, window, cx));
    });
  }

  /// Asks before an automation is deleted: it cannot be brought back.
  fn confirm_delete(&mut self, automation: &Automation, window: &mut Window, cx: &mut Context<Self>) {
    let (store, id, name) = (self.store.clone(), automation.id.clone(), automation.name.clone());
    let page = cx.weak_entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (store, id, page) = (store.clone(), id.clone(), page.clone());
      alert.centered_modal().title(trf("autoDeleteName", &[&name])).description(tr("autoConversationsStayFailed")).show_cancel(true).on_ok(
        move |_, _, cx| {
          // A draft of it would bring it back when saved.
          let _ = page.update(cx, |page, cx| {
            page.draft.take_if(|(form, _)| form.read(cx).original.as_ref().is_some_and(|saved| saved.id == id));
          });
          update_agents(&store, cx, |agents| agents.automations.retain(|other| other.id != id));
          true
        },
      )
    });
  }

  /// One saved automation in the list: its name, and under it when it runs next or what went wrong.
  fn list_item(&self, automation: &Automation, selected: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let id = automation.id.clone();
    // A failure is shown until a later run succeeds, so that a run nobody watched is not missed.
    let (state, color) = match automation.runs.last().map(|run| &run.outcome) {
      Some(RunOutcome::Running) => (tr("automationsPageRunning").to_string(), palette.text_secondary),
      Some(RunOutcome::Failed(_)) => (tr("autoLastRunFailed").to_string(), cx.theme().danger),
      _ => (next_run_label(automation), palette.text_secondary),
    };
    Button::new(SharedString::from(format!("automation-item-{id}")))
      .ghost()
      .selected(selected)
      .w_full()
      .h_auto()
      .py_1p5()
      .accessibility_label(automation.name.clone())
      .child(
        v_flex()
          .w_full()
          .items_start()
          .child(div().w_full().truncate().child(automation.name.clone()))
          .child(div().w_full().truncate().text_size(FONT_SIZE_SM).text_color(color).child(state)),
      )
      .on_click(cx.listener(move |this, _, _, cx| {
        (this.selected, this.writing) = (Some(id.clone()), false);
        cx.notify();
      }))
  }

  /// The left column: the heading, the button for a new automation and the saved ones.
  fn render_list(&self, automations: &[Automation], palette: &Colors, cx: &mut Context<Self>) -> impl IntoElement {
    // While the editor is shown, the list marks what it is writing instead of what was chosen before.
    let writing = self.draft.as_ref().filter(|_| self.writing).map(|(form, _)| form.read(cx).original.as_ref().map(|saved| saved.id.clone()));
    let marked = writing.clone().unwrap_or_else(|| self.selected.clone());
    let new = Button::new("automation-new")
      .ghost()
      .selected(writing == Some(None))
      .small()
      .w_full()
      .justify_start()
      .icon(Icon::empty().path("icons/plus.svg"))
      .label(tr("autoNewAutomation"))
      .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)));
    let items: Vec<AnyElement> =
      automations.iter().map(|automation| self.list_item(automation, marked.as_ref() == Some(&automation.id), cx).into_any_element()).collect();
    let none = items.is_empty().then(|| div().py_6().text_center().text_color(palette.text_secondary).child(tr("autoNoAutomationsYet")));
    v_flex()
      .w_64()
      .flex_none()
      .h_full()
      .border_r_1()
      .border_color(palette.border)
      // The column beside the rail has the rail's fill, like the lists of the other pages.
      .bg(crate::theme::surface(palette.rail, cx))
      .child(div().px_4().pt_3().pb_2().text_lg().font_weight(FontWeight::SEMIBOLD).child(tr("commonAutomations")))
      .child(div().px_2().child(new))
      .child(v_flex().id("automation-list").flex_1().min_h_0().overflow_y_scroll().gap_0p5().p_2().children(items).children(none))
  }

  /// What the right side says while no automation is chosen.
  fn render_introduction(&self, cx: &mut Context<Self>) -> AnyElement {
    Empty::new()
      .size_full()
      .header(
        EmptyHeader::new()
          .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/clock.svg").size_4()))
          .title(EmptyTitle::new().child(tr("commonAutomations")))
          .description(EmptyDescription::new().child(tr("autoPickAutomationList"))),
      )
      .child(
        Button::new("automation-new-empty")
          .small()
          .primary()
          .label(tr("autoNewAutomation"))
          .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
      )
      // Said here, where someone about to schedule their first one reads it.
      .child(div().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(tr("autoAutomationsRun")))
      .into_any_element()
  }

  /// The chosen automation: what it is, what can be done with it, and its latest runs, the newest first.
  fn render_detail(&self, automation: Automation, projects: &[(PathBuf, String)], cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let project = projects.iter().find(|(path, _)| *path == automation.project).map_or(tr("autoProjectNotListed"), |(_, name)| name.as_str());
    let mut facts = format!("{project} · {} · {}", tr(schedule_label(&automation)), next_run_label(&automation));
    // The next run is told on this computer's clock; a schedule meant in another zone says which.
    if !automation.zone.is_empty() {
      facts = format!("{facts} · {}", automation.zone);
    }
    let (run, edited, removed) = (automation.clone(), automation.clone(), automation.clone());
    let (store, switched) = (self.store.clone(), automation.id.clone());
    let actions = h_flex()
      .flex_none()
      .gap_2()
      .items_center()
      .child(
        Button::new("automation-run")
          .outline()
          .small()
          .icon(Icon::empty().path("icons/play.svg"))
          .label(tr("automationsPageRunNow"))
          .on_click(cx.listener(move |this, _, window, cx| this.run(run.clone(), window, cx))),
      )
      .child(
        Button::new("automation-edit")
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/pencil.svg"))
          .tooltip(tr("commonEdit"))
          .on_click(cx.listener(move |this, _, window, cx| this.edit(Some(edited.clone()), window, cx))),
      )
      .child(
        Button::new("automation-remove")
          .ghost()
          .small()
          .icon(IconName::Delete)
          .tooltip(tr("commonDelete"))
          .on_click(cx.listener(move |this, _, window, cx| this.confirm_delete(&removed, window, cx))),
      )
      .child(
        // A finished single run has nothing to switch on until it is given a new time.
        Switch::new("automation-on")
          .accessibility_label(tr("autoAutomationEnabled"))
          .checked(automation.enabled)
          .when(automation.completed, |switch| switch.tooltip(tr("autoEditScheduleAgain")))
          .on_click(move |value, _, cx| {
            let (value, id) = (*value, switched.clone());
            update_agents(&store, cx, |agents| {
              agents.automations.iter_mut().filter(|other| other.id == id).for_each(|other| other.switch(value, since_epoch().as_secs()))
            });
          }),
      );
    let header = h_flex()
      .flex_none()
      .gap_3()
      .px_4()
      .py_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(automation.name.clone()))
          .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(facts)),
      )
      .child(actions);
    let runs = automation.runs.iter().rev().map(|run| {
      let when = local(run.started).map_or_else(String::new, |at| at.strftime("%Y-%m-%d %H:%M").to_string());
      let (said, color) = match &run.outcome {
        RunOutcome::Running => (tr("automationsPageRunning").to_string(), palette.text_secondary),
        RunOutcome::Succeeded => (tr("commonSucceeded").to_string(), palette.text_secondary),
        RunOutcome::Failed(reason) => (trf("autoReasonFailed", &[&reason]), cx.theme().danger),
      };
      let attempt = if run.attempt > 1 { trf("automationsPageTry", &[&run.attempt]) } else { String::new() };
      h_flex()
        .gap_3()
        .py_2()
        .items_start()
        .border_b_1()
        .border_color(palette.border)
        .child(div().w_32().flex_none().child(Label::new(when)))
        .child(div().flex_1().min_w_0().child(Label::new(format!("{said}{attempt}")).text_color(color)))
    });
    let never = automation.runs.is_empty().then(|| div().py_4().text_color(palette.text_secondary).child(tr("autoNoRunsYet")));
    v_flex()
      .size_full()
      .child(header)
      .child(v_flex().id("automation-runs").flex_1().min_h_0().overflow_y_scroll().px_4().children(runs).children(never))
      .into_any_element()
  }
}

// Draw the list at the left and, beside it, the editor, the chosen automation or the introduction.
impl Render for AutomationsPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let automations = self.store.preferences(cx).agents.automations;
    let projects = self.projects(cx);
    let chosen = automations.iter().find(|automation| self.selected.as_ref() == Some(&automation.id)).cloned();
    let list = self.render_list(&automations, &palette, cx);
    let editor = self.draft.as_ref().filter(|_| self.writing).map(|(form, _)| form.clone().into_any_element());
    let main = match (editor, chosen) {
      (Some(editor), _) => editor,
      (None, Some(automation)) => self.render_detail(automation, &projects, cx),
      (None, None) => self.render_introduction(cx),
    };
    h_flex()
      .id("automations-view")
      .test_support()
      .track_focus(&self.focus)
      .size_full()
      .items_start()
      .overflow_hidden()
      .text_size(FONT_SIZE)
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(list)
      .child(div().flex_1().min_w_0().h_full().child(main))
  }
}
