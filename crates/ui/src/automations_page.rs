//! The Automations page of the rail: the profile's automations in a list and, beside it, the chosen one's runs or the editor that
//! writes one, by hand or from a ready-made task.

use crate::strings::{tr, translate, trf, trn, Locale};
use crate::time_periods::row_heading;
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Assistant},
  automation_writer::{self, Field},
  components::{
    choice_row, icon_tile, list_heading, row_name, rows, scrolling_row, soft_input, thinking_dots, CenteredModal as _, KeyboardStop as _,
  },
  settings::{SettingsModel, Store},
  theme::{colors, Colors, FONT_SIZE, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    label::Label,
    resizable::{h_resizable, resizable_panel},
    stepper::{Stepper, StepperItem},
    switch::Switch,
    time_field::{TimeField, TimeFieldState},
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  *,
};
use jiff::{tz::TimeZone, Timestamp};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::{
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};
use ws_process::CancelToken;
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

// The instructions are known by their English text, as other texts that come as data.
impl Template {
  /// Whether `text` is this template's instructions in any language, so that its card stays chosen when the language changes.
  pub(crate) fn wrote(&self, text: &str) -> bool {
    Locale::ALL.into_iter().any(|locale| translate(locale, &self.prompt) == text)
  }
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

/// When a run started, with the day told the way the next run tells it: by name while it is today or yesterday.
fn run_time_label(started: u64) -> String {
  let (Some(at), Some(today)) = (local(started), local(since_epoch().as_secs())) else { return String::new() };
  let time = at.strftime("%H:%M");
  if at.date() == today.date() {
    trf("autoTodayTime", &[&time])
  } else if today.date().yesterday().is_ok_and(|yesterday| yesterday == at.date()) {
    trf("autoYesterdayTime", &[&time])
  } else if at.year() == today.year() {
    format!("{} {time}", at.strftime("%a %-d %b"))
  } else {
    format!("{} {time}", at.strftime("%-d %b %Y"))
  }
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

/// A ready-made task as a card: its icon, its name and how often it runs.
fn template_card(template: &Template, palette: &Colors) -> Button {
  let words = v_flex()
    .min_w_0()
    .items_start()
    .child(div().w_full().truncate().child(tr(&template.name).to_string()))
    .child(div().w_full().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr(template.every.label())));
  Button::new(SharedString::from(format!("automation-template-{}", template.name)))
    .outline()
    // The theme's thin line in place of the kit's control outline, which is too strong for a grid of cards.
    .border_color(palette.border)
    .h_auto()
    .p_2()
    .justify_start()
    .accessibility_label(tr(&template.name).to_string())
    .child(h_flex().w_full().gap_2().items_center().child(icon_tile(template.icon.clone(), None, palette)).child(words))
}

/// One step of the task: its icon on the line, and beside it the title over the control.
fn step(icon: &'static str, title: &'static str, control: impl IntoElement) -> StepperItem {
  // A step is only as wide as its content unless stretched, and the control has to take the room beside the icon.
  StepperItem::new()
    .icon(Icon::empty().path(icon))
    .items_stretch()
    .child(v_flex().flex_1().min_w_0().gap_2().text_size(FONT_SIZE).child(Label::new(title).font_weight(FontWeight::SEMIBOLD)).child(control))
}

/// Content under the heading that names it.
fn titled(title: &'static str, content: impl IntoElement) -> Div {
  v_flex().gap_2().child(Label::new(title).font_weight(FontWeight::SEMIBOLD)).child(content)
}

/// A titled text of the chosen automation inside one bordered box.
fn section(title: &'static str, palette: &Colors, content: impl IntoElement) -> Div {
  titled(title, div().p_4().rounded_lg().border_1().border_color(palette.border).child(content))
}

/// Tells the page that the editor is finished with.
enum FormEvent {
  /// The written automation was kept; this is its id.
  Saved(String),
  /// The draft is to be thrown away.
  Cancelled,
}

/// The field an agent is writing. Dropping it, as when the editor is closed, stops the agent.
struct Generating {
  field: Field,
  cancel: CancelToken,
}

// The run has no one to answer once the editor lets go of it.
impl Drop for Generating {
  fn drop(&mut self) {
    self.cancel.cancel();
  }
}

/// The editor on the page: the automation being written.
struct AutomationForm {
  store: Store,
  /// Starts the agent that writes a field, with the credentials of the automation's project.
  workspace: WeakEntity<Workspace>,
  /// The field being written by an agent; only one is written at a time.
  generating: Option<Generating>,
  /// The automation being changed; a new one has none.
  original: Option<Automation>,
  projects: Vec<(PathBuf, String)>,
  name: Entity<InputState>,
  prompt: Entity<TextareaState>,
  time: Entity<TimeFieldState>,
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

  /// Fills the name, the instructions and the frequency from a ready-made task.
  fn apply(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
    self.name.update(cx, |name, cx| name.set_value(tr(&template.name).to_string(), window, cx));
    // The instructions are data written in English, so they are shown, and kept, in the language in use.
    self.prompt.update(cx, |prompt, cx| prompt.set_value(tr(&template.prompt).to_string(), window, cx));
    (self.repeat, self.every) = (true, template.every);
    cx.notify();
  }

  /// What a field holds now.
  fn written(&self, field: Field, cx: &App) -> SharedString {
    match field {
      Field::Name => self.name.read(cx).value(),
      Field::Instructions => self.prompt.read(cx).value(),
    }
  }

  /// Has the chosen agent write `field` from what both fields hold, in the background.
  fn generate(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
    let (name, instructions) = (self.written(Field::Name, cx), self.written(Field::Instructions, cx));
    let (Some(request), None) = (automation_writer::request(field, &name, &instructions), &self.generating) else { return };
    let run = chat_agents(&self.store, cx).into_iter().find(|assistant| assistant.id == self.agent).zip(self.workspace.upgrade()).map(
      |(assistant, workspace)| {
        workspace.read(cx).writing_run(&self.project, &assistant, automation_writer::SYSTEM, None, ws_conversation::Purpose::Automation, cx)
      },
    );
    let run = match run.unwrap_or_else(|| Err("The AI agent cannot be started.".into())) {
      Ok(run) => run,
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    };
    let cancel = CancelToken::default();
    self.generating = Some(Generating { field, cancel: cancel.clone() });
    let before = self.written(field, cx);
    let work = cx.background_executor().spawn(async move { run.ask(automation_writer::SYSTEM, &request, &cancel) });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      // A closed editor is gone by now, and the answer with it.
      let _ = this.update_in(cx, |this, window, cx| this.finish_generating(field, before, result, window, cx));
    })
    .detach();
    cx.notify();
  }

  /// Puts the agent's answer in its field, unless the field was changed while the agent wrote.
  fn finish_generating(&mut self, field: Field, before: SharedString, result: Result<String, String>, window: &mut Window, cx: &mut Context<Self>) {
    self.generating = None;
    cx.notify();
    let text = result.and_then(|answer| automation_writer::answer(field, &answer).ok_or_else(|| tr("autoGenerateEmpty").into()));
    let text = match text {
      Ok(text) if self.written(field, cx) == before => text,
      Ok(_) => {
        window.push_notification(crate::failure(tr("autoGenerateChanged")), cx);
        return;
      }
      Err(error) => {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    };
    // Replaced, not set, so that undo brings back what the user had typed.
    match field {
      Field::Name => self.name.update(cx, |name, cx| name.replace_all(text, window, cx)),
      Field::Instructions => self.prompt.update(cx, |prompt, cx| prompt.replace_all(text, window, cx)),
    }
  }

  /// The button inside a field that has an agent write it. It needs something written in either field to start from.
  fn generate_button(&self, field: Field, cx: &mut Context<Self>) -> Button {
    let id = match field {
      Field::Name => "automation-generate-name",
      Field::Instructions => "automation-generate-instructions",
    };
    let blank = |field| self.written(field, cx).trim().is_empty();
    let nothing = blank(Field::Name) && blank(Field::Instructions);
    let running = self.generating.as_ref().map(|generating| generating.field);
    Button::new(id)
      .xsmall()
      .ghost()
      .icon(Icon::empty().path("icons/sparkles.svg"))
      .label(tr("autoGenerate"))
      .loading(running == Some(field))
      .disabled(nothing || running.is_some())
      .on_click(cx.listener(move |this, _, window, cx| this.generate(field, window, cx)))
  }

  /// The automation with the written schedule, or why the schedule cannot be used. The preview of the next run and saving both
  /// go through here, so that what is shown is what gets kept.
  fn scheduled(&self, cx: &App) -> Result<Automation, &'static str> {
    let now = since_epoch();
    let every = if self.repeat { self.every } else { Every::Day };
    let mut automation = self.original.clone().unwrap_or_else(|| Automation { id: now.as_nanos().to_string(), enabled: true, ..Default::default() });
    // The field always holds a time of the day; one that repeats within a day counts from now and does not look at it.
    let time = self.time.read(cx).time();
    let (hour, minute) = (time.hour(), time.minute());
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
    if !written.is_empty() && !templates.iter().any(|template| template.wrote(&written)) {
      return None;
    }
    let cards = templates.into_iter().map(|template| {
      let chosen = template.wrote(&written);
      template_card(&template, palette).selected(chosen).on_click(cx.listener(move |this, _, window, cx| this.apply(template.clone(), window, cx)))
    });
    Some(div().grid().grid_cols(3).gap_2().children(cards))
  }

  /// The task as numbered steps under each other: a ready-made one to start from, if offered, then its name and instructions.
  fn render_steps(&self, templates: Option<Div>, window: &Window, cx: &mut Context<Self>) -> Stepper {
    // The steps fill up to the first field that is still empty; with both written, all of them are filled.
    let unnamed = self.name.read(cx).value().trim().is_empty();
    let offered = usize::from(templates.is_some());
    let current = offered + usize::from(!unnamed);
    let templates = templates.map(|cards| step("icons/layout-template.svg", tr("autoStartTemplate"), cards).pb_6());
    let name_button = self.generate_button(Field::Name, cx);
    let prompt_button = self.generate_button(Field::Instructions, cx);
    let name = step("icons/type.svg", tr("commonName"), soft_input(&self.name, cx).suffix(name_button)).pb_6();
    // A multi-line field takes no suffix, so the box around it and its button is drawn here, with the ring of the focused field.
    let palette = colors(cx);
    let focused = self.prompt.focus_handle(cx).is_focused(window);
    let written = v_flex()
      .rounded(cx.theme().radius)
      .border_1()
      .border_color(if focused { cx.theme().ring } else { palette.border })
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .child(Textarea::new(&self.prompt).appearance(false).h(rems(10.)))
      .child(h_flex().justify_end().p_1().child(prompt_button));
    let prompt = step("icons/text-align-start.svg", tr("autoInstructions"), written);
    Stepper::new("automation-steps").vertical().selected_index(current).items(templates.into_iter().chain([name, prompt]))
  }

  /// How often, then the day and the time where they mean something for that choice, and whether the runs share a conversation,
  /// as rows of one box. Under the box is when that makes it run next.
  fn render_schedule(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    // A single run comes first and stands for no period; the periods follow, shortest first.
    let periods = std::iter::once((None, SharedString::from(tr("automationsPageOnce"))))
      .chain(Every::ALL.into_iter().map(|every| (Some(every), tr(every.label()).into())))
      .collect();
    // A single run keeps the period chosen before it, in case repeating is picked again.
    let set_often = Self::setter(cx, |this, value: Option<Every>| (this.repeat, this.every) = (value.is_some(), value.unwrap_or(this.every)));
    let often =
      choice_row("automation-every", "icons/calendar-clock.svg", tr("commonRepeat"), periods, self.repeat.then_some(self.every), &palette, set_often);
    let weekdays = (self.repeat && self.every == Every::Week).then(|| {
      let days = (0i8..).zip(WEEKDAYS).map(|(day, name)| (day, SharedString::from(tr(name)))).collect();
      let set_day = Self::setter(cx, |this, value| this.weekday = value);
      choice_row("automation-weekday", "icons/calendar-days.svg", tr("autoDay"), days, self.weekday, &palette, set_day)
    });
    // The Kit's time field, with the soft fill and border of the form's other fields, at the end of its row.
    let time = (!self.repeat || !self.every.within_day()).then(|| {
      let field = TimeField::new(&self.time).small().w_24().bg(crate::theme::raised(palette.surface_alt, cx)).border_color(palette.border);
      h_flex().h_9().px_2().items_center().justify_between().child(row_name("icons/clock.svg", tr("commonTime"), &palette)).child(field)
    });
    // Only a repeating automation has earlier runs to go on from.
    let same = self.repeat.then(|| {
      let set = Self::setter(cx, |this, value| this.same_conversation = value);
      let switch = Switch::new("automation-same")
        .accessibility_label(tr("autoKeepOne"))
        .checked(self.same_conversation)
        .on_click(move |value, _, cx| set(*value, cx));
      // The hint belongs to the switch, so it stays in its row, under the words and in line with them.
      v_flex()
        .p_2()
        .gap_1()
        .border_t_1()
        .border_color(palette.border)
        .child(
          h_flex().gap_2().items_center().justify_between().child(row_name("icons/message-square.svg", tr("autoKeepOne"), &palette)).child(switch),
        )
        .child(div().pl_6().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("autoKeepOneHint")))
    });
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
    let settings = rows(&palette).child(often).children(weekdays).children(time).children(same);
    v_flex().gap_2().child(settings).child(next.px_2().text_size(FONT_SIZE_SM))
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
      Some(other) => {
        // The account is chosen on the page, maybe while the form was open, so the saved one stays unless the agent changed.
        let account = if other.agent == automation.agent { std::mem::take(&mut other.account) } else { String::new() };
        *other = Automation { runs: std::mem::take(&mut other.runs), retry_at: 0, account, ..automation };
      }
      None => agents.automations.push(automation),
    });
    cx.emit(FormEvent::Saved(id));
  }
}

// Draw the editor: its title stays on top, and below it the task, closed by its buttons, with the agent and the schedule beside it.
impl Render for AutomationForm {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let agents = chat_agents(&self.store, cx);
    let projects = self.projects.iter().map(|(path, name)| (path.clone(), name.clone().into())).collect();
    let set_project = Self::setter(cx, |this, value| this.project = value);
    let project =
      choice_row("automation-project", "icons/folder.svg", tr("projectModalProject"), projects, self.project.clone(), &palette, set_project);
    let names = agents.iter().map(|assistant| (assistant.id.clone(), assistant.name.clone().into())).collect();
    // Another agent has other models, so its choices start over.
    let set_agent = Self::setter(cx, |this, value| (this.agent, this.model, this.effort) = (value, String::new(), String::new()));
    let agent = choice_row("automation-agent", "icons/bot.svg", tr("toolStepsAgent"), names, self.agent.clone(), &palette, set_agent);
    let chosen = agents.iter().find(|assistant| assistant.id == self.agent);
    // The empty value keeps what new conversations ask for, and says which of the two it stands for.
    let choices = |usual: &str, list: Option<&Vec<crate::assistants::Choice>>| {
      std::iter::once((String::new(), SharedString::from(tr(usual))))
        .chain(list.into_iter().flatten().map(|choice| (choice.name.clone(), tr(choice.title.as_ref().unwrap_or(&choice.name)).to_string().into())))
        .collect::<Vec<_>>()
    };
    let set_model = Self::setter(cx, |this, value| this.model = value);
    let models = choices("Default model", chosen.map(|assistant| &assistant.models));
    let model = choice_row("automation-model", "icons/box.svg", tr("commonModel"), models, self.model.clone(), &palette, set_model);
    let set_effort = Self::setter(cx, |this, value| this.effort = value);
    let efforts = choices("Default reasoning", chosen.map(|assistant| &assistant.efforts));
    let effort = choice_row("automation-effort", "icons/brain.svg", tr("autoReasoning"), efforts, self.effort.clone(), &palette, set_effort);
    let title = if self.original.is_some() { tr("autoEditAutomation") } else { tr("autoNewAutomation") };
    // A saved automation already has its task, so the ready-made ones are only for a new one.
    let templates = if self.original.is_none() { self.render_templates(&palette, cx) } else { None };
    let runner = rows(&palette).child(project).child(agent).child(model).child(effort);
    let missing = self.missing(cx);
    let save = if self.original.is_some() { tr("commonSave") } else { tr("automationsPageCreate") };
    let header = h_flex()
      .flex_none()
      .h_10()
      .px_4()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
    // The buttons close the task, under the instructions they keep. What is still missing is said beside the button it disables.
    let actions = h_flex()
      .pt_4()
      .gap_2()
      .items_center()
      .child(div().flex_1().min_w_0().text_right().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).children(missing))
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
    // The task is written in a column of readable width in the middle of the room left of the settings.
    let written = v_flex().w_full().max_w(rems(48.)).mx_auto().p_6().child(self.render_steps(templates, window, cx)).child(actions);
    // Who runs it and when stay in a column of fixed width at the right. Each column scrolls on its own under the header.
    let settings =
      v_flex().id("automation-settings").w_80().flex_none().h_full().overflow_y_scroll().border_l_1().border_color(palette.border).child(
        // The first box needs no heading, as each of its rows names itself.
        v_flex().p_4().gap_6().child(runner).child(titled(tr("backupPageSchedule"), self.render_schedule(cx))),
      );
    let columns =
      h_flex().flex_1().min_h_0().child(div().id("automation-fields").flex_1().min_w_0().h_full().overflow_y_scroll().child(written)).child(settings);
    v_flex().size_full().text_size(FONT_SIZE).child(header).child(columns)
  }
}

/// Whether the latest run of an automation is still going, whatever its schedule says.
fn is_running(automation: &Automation) -> bool {
  matches!(automation.runs.last().map(|run| &run.outcome), Some(RunOutcome::Running))
}

/// The line of a run that lists its solved and its still unsolved issues; `None` for a run that named neither.
fn issues_line(solved: &BTreeSet<u64>, unsolved: &BTreeSet<u64>) -> Option<String> {
  let listed = |issues: &BTreeSet<u64>| issues.iter().map(|number| format!("#{number}")).collect::<Vec<_>>().join(", ");
  let solved = (!solved.is_empty()).then(|| trf("automationsRunSolved", &[&listed(solved)]));
  let unsolved = (!unsolved.is_empty()).then(|| trf("automationsRunUnsolved", &[&listed(unsolved)]));
  let parts: Vec<String> = solved.into_iter().chain(unsolved).collect();
  (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The mark of how a run went, with the icons and colors of the thread list; without a run it is a muted clock.
fn outcome_mark(outcome: Option<&RunOutcome>, cx: &App) -> AnyElement {
  let icon = |path: &'static str, tint: Hsla| Icon::empty().path(path).size_4().text_color(tint).into_any_element();
  let mark = match outcome {
    Some(RunOutcome::Running) => thinking_dots("automation-working-dots", cx.theme().warning).into_any_element(),
    Some(RunOutcome::Succeeded) => icon("icons/circle-check.svg", cx.theme().success),
    Some(RunOutcome::Failed(_)) => icon("icons/circle-alert.svg", cx.theme().danger),
    None => icon("icons/clock.svg", cx.theme().muted_foreground),
  };
  // One box for every mark, so that the words beside them share an edge.
  div().size_4().flex().flex_none().items_center().justify_center().child(mark).into_any_element()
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
  /// The conversation of the run whose group of conversations is unfolded.
  unfolded: Option<String>,
  /// Keeps the keyboard on the page once the editor, which had it, is gone.
  focus: FocusHandle,
  /// Narrows the list to the automations whose name holds what is typed.
  search: Entity<InputState>,
  /// How far down the list is, for the scrollbar laid over it.
  scroll: ScrollHandle,
  _subscriptions: Vec<Subscription>,
}

impl AutomationsPage {
  /// Makes the page. It redraws when the settings change, as when a run was started or another window edited the list, and
  /// when the search is typed in.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("autoSearchAutomations")));
    let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify()), cx.observe(&search, |_, _, cx| cx.notify())];
    Self {
      store: Store(model),
      workspace,
      selected: None,
      draft: None,
      writing: false,
      unfolded: None,
      focus: cx.focus_handle(),
      search,
      scroll: ScrollHandle::new(),
      _subscriptions: subscriptions,
    }
  }

  /// The letter of a project in its color, as the thread list shows it; a folder stands for one that is not listed.
  fn project_mark(&self, project: &Path, cx: &App) -> AnyElement {
    let mark = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).project_mark(project, cx));
    mark.map_or_else(
      || Icon::empty().path("icons/folder.svg").size_3p5().text_color(cx.theme().muted_foreground).into_any_element(),
      IntoElement::into_any_element,
    )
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
    // The editor takes the place of the automation and of the run beside it.
    self.close_run(window, cx);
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
    // A new automation starts at nine in the morning.
    let (hour, minute) = next.map_or((9, 0), |(hour, minute, _)| (hour, minute));
    let weekday = next.map_or(0, |(.., day)| day);
    let projects = self.projects(cx);
    let store = self.store.clone();
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("autoAutomationTitle")).default_value(saved.name.clone()));
    let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("autoShouldAgentEach")).default_value(saved.prompt.clone()));
    let time = cx.new(|cx| {
      let mut state = TimeFieldState::new(window, cx);
      // Setting the time here emits no change event, so opening the editor does not count as an edit.
      state.set_time(jiff::civil::time(hour, minute, 0, 0), window, cx);
      state
    });
    let focused = name.clone();
    let form = cx.new(|cx| AutomationForm {
      _subscriptions: vec![
        cx.observe(&name, |_, _, cx| cx.notify()),
        cx.observe(&prompt, |_, _, cx| cx.notify()),
        cx.observe(&time, |_, _, cx| cx.notify()),
      ],
      store,
      workspace: self.workspace.clone(),
      generating: None,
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
        this.close_run(window, cx);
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

  /// Opens the editor for a new automation filled from a ready-made task.
  fn start_from(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
    self.edit(None, window, cx);
    // No editor opens without a project and an agent to write one for.
    let Some((form, _)) = self.draft.as_ref().filter(|_| self.writing) else { return };
    form.update(cx, |form, cx| {
      // A draft that was taken up again may hold the user's own words, which a task never replaces.
      let written = form.prompt.read(cx).value();
      if written.is_empty() || templates().iter().any(|template| template.wrote(&written)) {
        form.apply(template, window, cx);
      }
    });
  }

  /// Starts a run and shows its conversation in the panel.
  fn run(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = self.workspace.clone();
    // Deferred, so that the window can read this page again while it takes the conversation up.
    window.defer(cx, move |window, cx| {
      let _ = workspace.update(cx, |workspace, cx| workspace.run_automation_now(automation, window, cx));
    });
  }

  /// Shows the conversation of a run in the panel at the right.
  fn open_run(&mut self, conversation: String, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = self.workspace.clone();
    window.defer(cx, move |window, cx| {
      let _ = workspace.update(cx, |workspace, cx| workspace.peek_automation_run(&conversation, window, cx));
    });
  }

  /// Closes the panel of a run, as when the page moves on to something else.
  fn close_run(&self, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = self.workspace.clone();
    window.defer(cx, move |_, cx| {
      let _ = workspace.update(cx, |workspace, cx| workspace.close_run_panel(cx));
    });
  }

  /// The panel of a run of `automation`: a row with what can be done with the panel, and under it the conversation as it goes on.
  /// Nothing while no run of this automation was chosen.
  fn render_run(&self, automation: &Automation, cx: &mut Context<Self>) -> Option<AnyElement> {
    let chat = self.workspace.upgrade()?.read(cx).panel_chat()?;
    let conversation = &chat.read(cx).conversation;
    let id = conversation.id.clone();
    if conversation.automation != automation.id && !automation.runs.iter().any(|run| run.conversation == id) {
      return None;
    }
    let started = run_time_label(conversation.started());
    let palette = colors(cx);
    let open = Button::new("automation-run-open")
      .ghost()
      .small()
      .icon(Icon::empty().path("icons/maximize-2.svg"))
      .tooltip(tr("automationsPageOpenConversation"))
      .accessibility_label(tr("automationsPageOpenConversation"))
      .on_click(cx.listener(move |this, _, window, cx| {
        let (workspace, id) = (this.workspace.clone(), id.clone());
        // Deferred, because showing the conversation takes this page off the screen.
        window.defer(cx, move |window, cx| {
          let _ = workspace.update(cx, |workspace, cx| workspace.open_automation_conversation(&id, window, cx));
        });
      }));
    let close = Button::new("automation-run-close")
      .ghost()
      .small()
      .icon(IconName::Close)
      .tooltip(tr("commonClose"))
      .accessibility_label(tr("commonClose"))
      .on_click(cx.listener(|this, _, window, cx| this.close_run(window, cx)));
    // As tall as the header beside it, so that the lines under the two meet.
    let header = h_flex()
      .flex_none()
      .h_10()
      .gap_2()
      .px_4()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(started))
      .child(open)
      .child(close);
    Some(
      v_flex()
        .id("automation-run-panel")
        .test_support()
        .size_full()
        .border_l_1()
        .border_color(palette.border)
        .child(header)
        .child(div().flex_1().min_h_0().w_full().child(chat))
        .into_any_element(),
    )
  }

  /// One line of the runs: the name of its conversation, or `said` for a run without one, and under a name what went wrong. The
  /// mark alone carries the color, so that a row of failures stays readable, and the times end at one
  /// edge, so that they can be compared down the list. A line whose conversation is still there opens it.
  fn run_row(&self, at: usize, outcome: Option<&RunOutcome>, said: String, started: u64, conversation: &str, cx: &mut Context<Self>) -> AnyElement {
    let title = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).conversation_title(conversation, cx));
    // A run that opened conversations of its own says how many, and shows them under itself once clicked.
    let group = self.workspace.upgrade().map(|workspace| workspace.read(cx).group_conversations(conversation, cx).len()).unwrap_or_default();
    let group = (group > 0).then(|| {
      let icon = if self.unfolded.as_deref() == Some(conversation) { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" };
      h_flex().gap_1().items_center().text_xs().text_color(cx.theme().muted_foreground).child(Icon::empty().path(icon).size_3p5()).child(trn(
        group,
        "automationsRunConversation",
        "automationsRunConversations",
      ))
    });
    // The mark already tells running from succeeded, so only a failure or a further try is worth a second line.
    let plain = matches!(outcome, None | Some(RunOutcome::Running | RunOutcome::Succeeded));
    let (said, detail) = match title {
      Some(title) if plain => (title, None),
      Some(title) => (title, Some(said)),
      None => (said, None),
    };
    // Which issues became of the run, so that it need not be opened and read to learn that.
    let (solved, unsolved) = self.workspace.upgrade().map(|workspace| workspace.read(cx).conversation_issues(conversation, cx)).unwrap_or_default();
    let issues = issues_line(&solved, &unsolved);
    let palette = colors(cx);
    let hover = crate::theme::raised(palette.hover, cx);
    let row = h_flex()
      .gap_2()
      .px_4()
      .py_2()
      .items_start()
      .when(at > 0, |row| row.border_t_1().border_color(palette.border))
      // As tall as a line of the words, so that the mark sits level with the first of them.
      .child(h_flex().h_5().flex_none().items_center().child(outcome_mark(outcome, cx)))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(said.clone()))
          .children(detail.map(|detail| div().text_xs().text_color(cx.theme().muted_foreground).child(detail)))
          .children(issues.map(|issues| div().text_xs().text_color(cx.theme().muted_foreground).child(issues)))
          .children(group),
      )
      .child(div().flex_none().text_xs().text_color(cx.theme().muted_foreground).child(run_time_label(started)));
    // A run that could not start has no conversation, and a deleted one is gone.
    let open = self.workspace.upgrade().is_some_and(|workspace| workspace.read(cx).has_conversation(conversation, cx));
    if !open {
      return row.into_any_element();
    }
    // The line whose conversation is in the panel stays marked.
    let chosen = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).panel_chat());
    let chosen = chosen.is_some_and(|chat| chat.read(cx).conversation.id == conversation);
    let conversation = conversation.to_string();
    row
      .when(chosen, |row| row.bg(hover))
      .id(SharedString::from(format!("automation-run-row-{conversation}-{started}")))
      .test_support()
      .keyboard_row(cx)
      .aria_label(said)
      .cursor_pointer()
      .hover(|row| row.bg(hover))
      .on_click(cx.listener(move |this, _, window, cx| {
        let grouped = this.workspace.upgrade().is_some_and(|workspace| !workspace.read(cx).group_conversations(&conversation, cx).is_empty());
        if grouped {
          this.unfolded = (this.unfolded.as_deref() != Some(conversation.as_str())).then(|| conversation.clone());
          cx.notify();
        }
        this.open_run(conversation.clone(), window, cx);
      }))
      .into_any_element()
  }

  /// Adds the lines of the conversations the unfolded run in `root` opened, set in from the run's own line.
  fn push_group_rows(&self, root: &str, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
    if self.unfolded.as_deref() != Some(root) {
      return;
    }
    let group = self.workspace.upgrade().map(|workspace| workspace.read(cx).group_conversations(root, cx)).unwrap_or_default();
    for (conversation, started, outcome) in group {
      let said = match &outcome {
        RunOutcome::Running => tr("automationsPageRunning").to_string(),
        RunOutcome::Succeeded => tr("commonSucceeded").to_string(),
        RunOutcome::Failed(reason) => trf("autoReasonFailed", &[&reason]),
      };
      let row = self.run_row(rows.len(), Some(&outcome), said, started, &conversation, cx);
      rows.push(div().pl_6().child(row).into_any_element());
    }
  }

  /// Asks before an automation is deleted: it cannot be brought back.
  fn confirm_delete(&mut self, automation: &Automation, window: &mut Window, cx: &mut Context<Self>) {
    let (store, id, name) = (self.store.clone(), automation.id.clone(), automation.name.clone());
    let page = cx.weak_entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (store, id, page) = (store.clone(), id.clone(), page.clone());
      alert.centered_modal().title(trf("autoDeleteName", &[&name])).description(tr("autoConversationsStayFailed")).show_cancel(true).on_ok(
        move |_, window, cx| {
          // A draft of it would bring it back when saved.
          let _ = page.update(cx, |page, cx| {
            page.close_run(window, cx);
            page.draft.take_if(|(form, _)| form.read(cx).original.as_ref().is_some_and(|saved| saved.id == id));
          });
          update_agents(&store, cx, |agents| agents.delete_automation(&id, since_epoch().as_secs()));
          true
        },
      )
    });
  }

  /// One saved automation in the list, on two lines like a thread: the mark of its latest run with its name, then its
  /// project and when it runs next.
  fn list_item(&self, automation: &Automation, selected: bool, projects: &[(PathBuf, String)], cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let hover = crate::theme::raised(palette.hover, cx);
    let id = automation.id.clone();
    let outcome = automation.runs.last().map(|run| &run.outcome);
    // A failure is shown until a later run succeeds, so that a run nobody watched is not missed.
    let failed = matches!(outcome, Some(RunOutcome::Failed(_)));
    let project = projects.iter().find(|(path, _)| *path == automation.project).map_or(tr("autoProjectNotListed"), |(_, name)| name.as_str());
    // A paused or finished one has no next run, so the line says so and how often it was meant to run.
    let state = if automation.completed { Some(tr("commonCompleted")) } else { (!automation.enabled).then(|| tr("automationsPagePaused")) };
    let next = if automation.enabled && !automation.completed { next_run_label(automation) } else { tr(schedule_label(automation)).to_string() };
    let title = h_flex()
      .gap_2()
      .items_center()
      .child(outcome_mark(outcome, cx))
      .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(automation.name.clone()));
    let about = h_flex()
      .gap_2()
      .items_center()
      .text_xs()
      .text_color(muted)
      .child(div().size_4().flex().flex_none().items_center().justify_center().child(self.project_mark(&automation.project, cx)))
      .child(div().min_w_0().truncate().child(project.to_string()))
      .when(failed, |line| line.child(div().flex_none().text_color(cx.theme().danger).child(tr("commonFailed"))))
      .children(state.map(|state| div().flex_none().child(state)))
      // The times of all rows end at one edge, so that they can be compared down the list.
      .child(div().flex_1())
      .child(div().flex_none().child(next));
    let card = v_flex()
      .id(SharedString::from(format!("automation-item-{id}")))
      .test_support()
      .keyboard_row(cx)
      .aria_label(automation.name.clone())
      .w_full()
      .p_2()
      .gap_1()
      .rounded_md()
      .cursor_pointer()
      .when(selected, |card| card.bg(hover))
      .hover(|card| card.bg(hover))
      .child(title)
      .child(about)
      .on_click(cx.listener(move |this, _, window, cx| {
        (this.selected, this.writing) = (Some(id.clone()), false);
        this.close_run(window, cx);
        cx.notify();
      }));
    div().flex_none().w_full().px_2().py_0p5().child(card).into_any_element()
  }

  /// The left column, laid out as the thread column is: the search field, the button for a new automation and the saved ones,
  /// what runs first and the rest under the time of their latest run.
  fn render_list(&self, automations: &[Automation], projects: &[(PathBuf, String)], cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // While the editor is shown, the list marks what it is writing instead of what was chosen before.
    let writing = self.draft.as_ref().filter(|_| self.writing).map(|(form, _)| form.read(cx).original.as_ref().map(|saved| saved.id.clone()));
    let marked = writing.clone().unwrap_or_else(|| self.selected.clone());
    let new = Button::new("automation-new")
      .ghost()
      .selected(writing == Some(None))
      .small()
      .icon(Icon::empty().path("icons/square-pen.svg").text_color(muted))
      .child(div().text_color(muted).child(tr("autoNewAutomation")))
      .accessibility_label(tr("autoNewAutomation"))
      .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)));
    let header = h_flex()
      .flex_none()
      .h_10()
      .px_3()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(Icon::new(IconName::Search).size_3p5().flex_none().text_color(muted))
      .child(div().flex_1().min_w_0().child(Input::new(&self.search).appearance(false)));
    let query = self.search.read(cx).value().trim().to_lowercase();
    let found: Vec<&Automation> = automations.iter().filter(|automation| automation.name.to_lowercase().contains(&query)).collect();
    let (running, mut others): (Vec<&Automation>, Vec<&Automation>) = found.into_iter().partition(|automation| is_running(automation));
    // The days are those of the user's clock. One that never ran is new rather than old, so it counts as of now.
    let zone = jiff::tz::TimeZone::system();
    let now = jiff::Timestamp::now();
    let ran = |automation: &Automation| automation.runs.last().map_or(now.as_second(), |run| i64::try_from(run.started).unwrap_or(i64::MAX));
    others.sort_by_key(|automation| std::cmp::Reverse(ran(automation)));
    let running = running.into_iter().map(|automation| (tr("commonRunning"), automation));
    let others = others.into_iter().enumerate().map(|(at, automation)| (row_heading(at, Some(ran(automation)), now, &zone), automation));
    let mut rows = Vec::new();
    let mut heading = "";
    for (next, automation) in running.chain(others) {
      // A heading goes wherever the stretch of the list changes.
      if next != heading {
        heading = next;
        rows.push(list_heading(SharedString::from(format!("automation-group-{next}")), next, cx));
      }
      rows.push(self.list_item(automation, marked.as_ref() == Some(&automation.id), projects, cx));
    }
    let none = rows.is_empty().then(|| {
      let said = if automations.is_empty() { tr("autoNoAutomationsYet") } else { tr("autoNoMatching") };
      div().py_6().px_3().text_center().text_color(palette.text_secondary).child(said)
    });
    let list = v_flex().id("automation-list").size_full().overflow_y_scroll().track_scroll(&self.scroll).pb_2().children(rows).children(none);
    // The split that holds the column gives it its width and draws the line at its right edge.
    v_flex()
      .size_full()
      .gap_2()
      // The column beside the rail has the rail's fill, like the lists of the other pages.
      .bg(crate::theme::surface(palette.rail, cx))
      .child(header)
      .child(h_flex().flex_none().px_2().justify_end().child(new))
      .child(scrolling_row(list, &self.scroll, "automation-scrollbar", cx))
  }

  /// What the right side says while no automation is chosen: the ready-made tasks, each a start for a new one.
  fn render_introduction(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let cards = templates().into_iter().map(|template| {
      template_card(&template, &palette).on_click(cx.listener(move |this, _, window, cx| this.start_from(template.clone(), window, cx)))
    });
    Empty::new()
      .size_full()
      .header(
        EmptyHeader::new()
          .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/clock.svg").size_4()))
          .title(EmptyTitle::new().child(tr("commonAutomations")))
          .description(EmptyDescription::new().child(tr("autoStartReadyMade"))),
      )
      .child(div().w_full().max_w(rems(40.)).grid().grid_cols(3).gap_2().children(cards))
      // Said here, where someone about to schedule their first one reads it.
      .child(div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("autoAutomationsRun")))
      .into_any_element()
  }

  /// The chosen automation: what it is told to do and its latest runs, the newest first, with what it is and what can be done
  /// with it in a panel at the right. While a run is followed `beside` it, that panel's place is taken, so those move to the
  /// top of the one column.
  fn render_detail(
    &self,
    automation: Automation,
    projects: &[(PathBuf, String)],
    beside: bool,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let project = projects.iter().find(|(path, _)| *path == automation.project).map_or(tr("autoProjectNotListed"), |(_, name)| name.as_str());
    let mut next = next_run_label(&automation);
    // The next run is told on this computer's clock; a schedule meant in another zone says which.
    if !automation.zone.is_empty() {
      next = format!("{next} · {}", automation.zone);
    }
    let fact = |mark: AnyElement, said: String| h_flex().gap_1p5().items_center().min_w_0().child(mark).child(div().truncate().child(said));
    let small_icon = |path: &'static str| Icon::empty().path(path).size_3p5().text_color(muted).into_any_element();
    // In a row above the instructions, or one under the other in the narrow panel.
    let facts = if beside { h_flex().flex_wrap().gap_4() } else { v_flex().items_start().gap_3() };
    let facts = facts
      .text_xs()
      .text_color(muted)
      .child(fact(self.project_mark(&automation.project, cx), project.to_string()))
      .child(fact(small_icon("icons/calendar-clock.svg"), tr(schedule_label(&automation)).to_string()))
      .child(fact(small_icon("icons/clock.svg"), next))
      // The meter of the account the runs use, which opens the choice of another one.
      .children(self.workspace.update(cx, |workspace, cx| workspace.render_automation_usage(&automation, cx)).ok().flatten());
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
    // As tall as the search row beside it, so that the lines under the two meet. The panel at the right has one of its own.
    let bar = || h_flex().flex_none().h_10().gap_3().px_4().items_center().border_b_1().border_color(palette.border);
    let header = bar().child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(automation.name.clone()));
    let mut runs: Vec<AnyElement> = Vec::new();
    for (at, run) in automation.runs.iter().rev().enumerate() {
      let said = match &run.outcome {
        RunOutcome::Running => tr("automationsPageRunning").to_string(),
        RunOutcome::Succeeded => tr("commonSucceeded").to_string(),
        RunOutcome::Failed(reason) => trf("autoReasonFailed", &[&reason]),
      };
      let attempt = if run.attempt > 1 { trf("automationsPageTry", &[&run.attempt]) } else { String::new() };
      runs.push(self.run_row(at, Some(&run.outcome), format!("{said}{attempt}"), run.started, &run.conversation, cx));
      self.push_group_rows(&run.conversation, &mut runs, cx);
    }
    // Only the latest runs are remembered. The conversations of older ones are still there, so they are listed here as well.
    let older = self.workspace.upgrade().map(|workspace| workspace.read(cx).automation_conversations(&automation.id, cx)).unwrap_or_default();
    for (conversation, started) in older {
      // A conversation of a group is shown under the run that opened it.
      let grouped = self.workspace.upgrade().is_some_and(|workspace| workspace.read(cx).in_group(&conversation, cx));
      if !grouped && !automation.runs.iter().any(|run| run.conversation == conversation) {
        runs.push(self.run_row(runs.len(), None, tr("autoEarlierRun").to_string(), started, &conversation, cx));
        self.push_group_rows(&conversation, &mut runs, cx);
      }
    }
    // The runs share one bordered box, as the groups of the editor do; without a run it says so instead.
    let history = if runs.is_empty() {
      section(tr("autoRuns"), &palette, div().text_color(palette.text_secondary).child(tr("autoNoRunsYet")))
    } else {
      v_flex()
        .gap_2()
        .child(Label::new(tr("autoRuns")).font_weight(FontWeight::SEMIBOLD))
        .child(v_flex().rounded_lg().border_1().border_color(palette.border).children(runs))
    };
    let instructions = section(tr("autoInstructions"), &palette, Label::new(automation.prompt.clone()));
    // A column of readable width in the middle of its side, spaced as the editor's is.
    let body = v_flex().w_full().max_w(rems(48.)).mx_auto().p_6().gap_6();
    let scrolled = |body: Div| div().id("automation-runs").flex_1().min_h_0().overflow_y_scroll().child(body);
    if beside {
      let body = body.child(facts).child(instructions).child(history);
      return v_flex().size_full().child(header.child(actions)).child(scrolled(body)).into_any_element();
    }
    let main = v_flex().size_full().min_w_0().child(header).child(scrolled(body.child(instructions).child(history)));
    // What can be done with the automation heads the panel, and what it is stands under that.
    let info = v_flex()
      .id("automation-info-panel")
      .test_support()
      .size_full()
      .border_l_1()
      .border_color(palette.border)
      .child(bar().justify_end().child(actions))
      .child(div().id("automation-facts").flex_1().min_h_0().overflow_y_scroll().p_4().child(facts));
    let rem = window.rem_size();
    h_resizable("automation-info-split")
      .child(resizable_panel().size_range(rem * 20.0..Pixels::MAX).child(main))
      .child(resizable_panel().size(rem * 20.).size_range(rem * 18.0..rem * 28.0).child(info))
      .into_any_element()
  }
}

// Draw the list at the left and, beside it, the editor, the chosen automation or the introduction.
impl Render for AutomationsPage {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let automations = self.store.preferences(cx).agents.automations;
    let projects = self.projects(cx);
    let chosen = automations.iter().find(|automation| self.selected.as_ref() == Some(&automation.id)).cloned();
    let list = self.render_list(&automations, &projects, cx);
    let editor = self.draft.as_ref().filter(|_| self.writing).map(|(form, _)| form.clone().into_any_element());
    let main = match (editor, chosen) {
      (Some(editor), _) => editor,
      (None, Some(automation)) => {
        // A run that was chosen is followed beside the automation, without leaving the page.
        let run = self.render_run(&automation, cx);
        let detail = self.render_detail(automation, &projects, run.is_some(), window, cx);
        match run {
          Some(run) => {
            let rem = window.rem_size();
            h_resizable("automation-run-split")
              .child(resizable_panel().size_range(rem * 20.0..Pixels::MAX).child(detail))
              .child(resizable_panel().size(rem * 30.).size_range(rem * 22.0..Pixels::MAX).child(run))
              .into_any_element()
          }
          None => detail,
        }
      }
      (None, None) => self.render_introduction(cx),
    };
    // The list's edge is dragged like the sidebar's, and both have the one width.
    let settings = self.store.0.clone();
    let split = h_resizable("automations-split")
      .on_resize(move |state, _, cx| crate::settings::remember_sidebar_width(&settings, state, cx))
      .child(
        resizable_panel()
          .size(crate::settings::sidebar_width(&self.store.0, cx))
          .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
          .fixed()
          .child(list),
      )
      .child(resizable_panel().child(div().size_full().min_w_0().child(main)));
    div()
      .id("automations-view")
      .test_support()
      .track_focus(&self.focus)
      .size_full()
      .overflow_hidden()
      .text_size(FONT_SIZE)
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(split)
  }
}
