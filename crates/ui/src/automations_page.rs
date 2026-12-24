//! The Automations page of the rail: ready-made tasks that run at once or on a schedule, the automations of the profile, and the
//! dialog that writes one.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Assistant},
  components::{icon_tile, section_heading, soft_input, CenteredModal as _},
  settings::{SettingsModel, Store},
  settings_window::{card, row},
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use jiff::{tz::TimeZone, Timestamp};
use serde::Deserialize;
use std::{
  path::PathBuf,
  time::{SystemTime, UNIX_EPOCH},
};
use ws_storage::{Automation, Every, RunOutcome};

/// The ready-made automations, kept as data so that they change without code.
const TEMPLATES: &str = include_str!("../assets/automations.json");

/// The days a weekly automation can run on, Monday first.
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// One ready-made automation.
#[derive(Clone, Deserialize)]
struct Template {
  id: String,
  name: String,
  description: String,
  icon: String,
  every: Every,
  prompt: String,
}

/// Reads the ready-made automations.
fn templates() -> Vec<Template> {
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
    return tr("Completed").into();
  }
  if !automation.enabled {
    return tr("Paused").into();
  }
  let now = since_epoch().as_secs();
  if automation.due(now) {
    return tr("Due now").into();
  }
  let (Some(next), Some(today)) = (local(automation.next_run()), local(now)) else { return String::new() };
  let time = next.strftime("%H:%M");
  if next.date() == today.date() {
    trf("Today {time}", &[&time])
  } else if today.date().tomorrow().is_ok_and(|tomorrow| tomorrow == next.date()) {
    trf("Tomorrow {time}", &[&time])
  } else {
    format!("{} {time}", next.strftime("%a %-d %b"))
  }
}

/// How often it runs, in words.
fn schedule_label(automation: &Automation) -> &'static str {
  if automation.once {
    tr("Once")
  } else {
    automation.every.label()
  }
}

/// The agents that can run without anybody at a terminal: those that talk as a chat.
fn chat_agents(store: &Store, cx: &App) -> Vec<Assistant> {
  enabled(&store.preferences(cx).agents).into_iter().filter(|assistant| !assistant.chat.is_empty()).collect()
}

/// A button that opens a menu of choices, each a value and the words shown for it. The chosen one is ticked.
fn choice_button<T: Clone + PartialEq + 'static>(
  id: &'static str,
  choices: Vec<(T, SharedString)>,
  current: T,
  choose: impl Fn(T, &mut App) + Clone + 'static,
) -> impl IntoElement {
  let label = choices.iter().find(|(value, _)| *value == current).map(|(_, label)| label.clone()).unwrap_or_default();
  Button::new(id).small().outline().label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
    for (value, label) in &choices {
      let (choose, value, checked) = (choose.clone(), value.clone(), *value == current);
      menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(move |_, _, cx| choose(value.clone(), cx)));
    }
    menu
  })
}

/// The dialog's content: the automation being written.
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
  advanced: bool,
  model: String,
  effort: String,
  same_conversation: bool,
}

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

  /// Keeps the written automation and closes the dialog.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_string();
    let prompt = self.prompt.read(cx).value().trim().to_string();
    if name.is_empty() || prompt.is_empty() {
      window.push_notification(crate::failure(tr("Give the automation a name and instructions.")), cx);
      return;
    }
    let now = since_epoch();
    let every = if self.repeat { self.every } else { Every::Day };
    let mut automation = self.original.clone().unwrap_or_else(|| Automation { id: now.as_nanos().to_string(), enabled: true, ..Default::default() });
    // The schedule starts over only when it was changed; an edit of the words leaves the next run where it was.
    let rescheduled = self.original.as_ref().is_none_or(|original| {
      let written = self.written_time(cx);
      let kept = local(original.next_run()).map(|next| (next.hour(), next.minute(), next.weekday().to_monday_zero_offset()));
      original.once == self.repeat
        || original.every != every
        || original.completed
        || kept.is_some_and(|(hour, minute, day)| {
          (every != Every::Hour && written != Some((hour, minute))) || (self.repeat && every == Every::Week && day != self.weekday)
        })
    });
    if rescheduled {
      // An hourly one counts from now; the others start the next time the clock shows the written time.
      let first = if self.repeat && every == Every::Hour {
        Some(now.as_secs() + every.seconds())
      } else {
        let Some((hour, minute)) = self.written_time(cx) else {
          window.push_notification(crate::failure(tr("Write the time as hours and minutes, such as 09:00.")), cx);
          return;
        };
        let weekday = (self.repeat && every == Every::Week).then_some(self.weekday);
        Automation::first_run(now.as_secs(), hour, minute, weekday, &TimeZone::system())
      };
      let Some(first) = first else {
        window.push_notification(crate::failure(tr("Could not work out the first run from this time.")), cx);
        return;
      };
      automation.last_run = first.saturating_sub(every.seconds());
      // A finished single run that is scheduled again is switched back on.
      if automation.completed {
        (automation.completed, automation.enabled) = (false, true);
      }
    }
    automation.name = name;
    automation.prompt = prompt;
    automation.project = self.project.clone();
    automation.agent = self.agent.clone();
    automation.every = every;
    automation.once = !self.repeat;
    automation.model = self.model.clone();
    automation.effort = self.effort.clone();
    automation.same_conversation = self.repeat && self.same_conversation;
    update_agents(&self.store, cx, |agents| match agents.automations.iter_mut().find(|other| other.id == automation.id) {
      // Runs may have started or ended while the form was open: the history is the saved one, and an edit calls off a waiting retry.
      Some(other) => *other = Automation { runs: std::mem::take(&mut other.runs), retry_at: 0, ..automation },
      None => agents.automations.push(automation),
    });
    window.close_dialog(cx);
  }
}

// Draw the instructions, the schedule and, when opened, the choices most people leave alone.
impl Render for AutomationForm {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let agents = chat_agents(&self.store, cx);
    let projects = self.projects.iter().map(|(path, name)| (path.clone(), name.clone().into())).collect();
    let project = choice_button("automation-project", projects, self.project.clone(), Self::setter(cx, |this, value| this.project = value));
    let names = agents.iter().map(|assistant| (assistant.id.clone(), assistant.name.clone().into())).collect();
    // Another agent has other models, so its choices start over.
    let agent = choice_button(
      "automation-agent",
      names,
      self.agent.clone(),
      Self::setter(cx, |this, value| (this.agent, this.model, this.effort) = (value, String::new(), String::new())),
    );
    let mut schedule = vec![row(
      tr("Repeat"),
      tr("Off runs it a single time."),
      Switch::new("automation-repeat").accessibility_label(tr("Repeat")).checked(self.repeat).on_click({
        let set = Self::setter(cx, |this, value| this.repeat = value);
        move |value, _, cx| set(*value, cx)
      }),
      &palette,
    )];
    if self.repeat {
      let choices = Every::ALL.into_iter().map(|every| (every, every.label().into())).collect();
      let every = choice_button("automation-every", choices, self.every, Self::setter(cx, |this, value| this.every = value));
      schedule.push(row(tr("Schedule"), tr("How often it runs."), every, &palette));
    }
    if self.repeat && self.every == Every::Week {
      let choices = (0..).zip(WEEKDAYS).map(|(day, name)| (day, tr(name).into())).collect();
      let day = choice_button("automation-weekday", choices, self.weekday, Self::setter(cx, |this, value| this.weekday = value));
      schedule.push(row(tr("Day"), tr("The day of the week."), day, &palette));
    }
    if !self.repeat || self.every != Every::Hour {
      let time = div().w_24().child(soft_input(&self.time, cx));
      schedule.push(row(tr("Time"), tr("On this computer's clock."), time, &palette));
    }
    let toggle = Button::new("automation-advanced")
      .ghost()
      .small()
      .label(tr("Advanced"))
      .icon(Icon::empty().path(if self.advanced { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }))
      .on_click(cx.listener(|this, _, _, cx| {
        this.advanced = !this.advanced;
        cx.notify();
      }));
    let advanced = self.advanced.then(|| {
      let chosen = agents.iter().find(|assistant| assistant.id == self.agent);
      let choices = |list: Option<&Vec<crate::assistants::Choice>>| {
        std::iter::once((String::new(), SharedString::from(tr("Default"))))
          .chain(list.into_iter().flatten().map(|choice| (choice.name.clone(), tr(choice.title.as_ref().unwrap_or(&choice.name)).to_string().into())))
          .collect::<Vec<_>>()
      };
      let model = choice_button(
        "automation-model",
        choices(chosen.map(|assistant| &assistant.models)),
        self.model.clone(),
        Self::setter(cx, |this, value| this.model = value),
      );
      let effort = choice_button(
        "automation-effort",
        choices(chosen.map(|assistant| &assistant.efforts)),
        self.effort.clone(),
        Self::setter(cx, |this, value| this.effort = value),
      );
      let mut rows =
        vec![row(tr("Model"), tr("Asked for on each run."), model, &palette), row(tr("Reasoning"), tr("How hard it thinks."), effort, &palette)];
      if self.repeat {
        let same = Switch::new("automation-same").accessibility_label(tr("Keep one conversation")).checked(self.same_conversation).on_click({
          let set = Self::setter(cx, |this, value| this.same_conversation = value);
          move |value, _, cx| set(*value, cx)
        });
        rows.push(row(tr("Keep one conversation"), tr("Later runs go on where the last one ended."), same, &palette));
      }
      card(&palette, rows)
    });
    let save = if self.original.is_some() { tr("Save") } else { tr("Create") };
    let body = v_flex()
      .id("automation-form")
      .gap_3()
      .max_h(rems(30.))
      .overflow_y_scroll()
      .child(soft_input(&self.name, cx))
      .child(Textarea::new(&self.prompt).h(rems(7.)))
      .child(card(
        &palette,
        vec![row(tr("Project"), tr("Where it works."), project, &palette), row(tr("Agent"), tr("Who is asked."), agent, &palette)],
      ))
      .child(card(&palette, schedule))
      .child(h_flex().child(toggle))
      .children(advanced);
    let actions = h_flex()
      .gap_2()
      .justify_end()
      .child(Button::new("automation-cancel").small().ghost().label(tr("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
      .child(Button::new("automation-save").small().primary().label(save).on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
    v_flex().gap_4().text_size(FONT_SIZE).child(body).child(actions)
  }
}

/// The content of the page.
pub(crate) struct AutomationsPage {
  store: Store,
  workspace: WeakEntity<Workspace>,
  search: Entity<InputState>,
  /// The project the ready-made automations work in, once one was chosen.
  project: Option<PathBuf>,
  _subscriptions: Vec<Subscription>,
}

impl AutomationsPage {
  /// Makes the page. It redraws when the settings change, as when a run was started or another window edited the list.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search")));
    let subscriptions = vec![
      cx.observe(&model, |_, _, cx| cx.notify()),
      cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          cx.notify();
        }
      }),
    ];
    Self { store: Store(model), workspace, search, project: None, _subscriptions: subscriptions }
  }

  /// The projects automations can work in.
  fn projects(&self, cx: &App) -> Vec<(PathBuf, String)> {
    self.workspace.upgrade().map(|workspace| workspace.read(cx).automation_projects()).unwrap_or_default()
  }

  /// The project the ready-made automations work in: the chosen one, else the open one, else the first listed.
  fn quick_project(&self, projects: &[(PathBuf, String)], cx: &App) -> Option<PathBuf> {
    let open = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).active_project());
    [self.project.clone(), open]
      .into_iter()
      .flatten()
      .find(|path| projects.iter().any(|(listed, _)| listed == path))
      .or_else(|| projects.first().map(|(path, _)| path.clone()))
  }

  /// The project and the agent a new automation starts with; without both there is nothing to write one for.
  fn defaults(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<(PathBuf, String)> {
    let project = self.quick_project(&self.projects(cx), cx);
    let agents = chat_agents(&self.store, cx);
    let preferred = self.store.preferences(cx).agents.default_agent;
    let agent = agents.iter().find(|assistant| assistant.id == preferred).or_else(|| agents.first()).map(|assistant| assistant.id.clone());
    let defaults = project.zip(agent);
    if defaults.is_none() {
      window.push_notification(crate::failure(tr("Add a project and turn on an agent that can chat first.")), cx);
    }
    defaults
  }

  /// Opens the dialog for a new automation, filled from a ready-made one, or for changing a saved one.
  fn edit(&mut self, original: Option<Automation>, template: Option<Template>, window: &mut Window, cx: &mut Context<Self>) {
    let (project, agent) = match &original {
      Some(automation) => (automation.project.clone(), automation.agent.clone()),
      None => match self.defaults(window, cx) {
        Some(defaults) => defaults,
        None => return,
      },
    };
    let saved = original.clone().unwrap_or_default();
    let name = template.as_ref().map_or_else(|| saved.name.clone(), |template| tr(&template.name).to_string());
    let prompt = template.as_ref().map_or_else(|| saved.prompt.clone(), |template| template.prompt.clone());
    let every = template.as_ref().map_or(saved.every, |template| template.every);
    // The time and the day shown are those of the next run.
    let next = original.as_ref().and_then(|automation| local(automation.next_run()));
    let time = next.as_ref().map_or_else(|| "09:00".to_string(), |next| next.strftime("%H:%M").to_string());
    let weekday = next.as_ref().map_or(0, |next| next.weekday().to_monday_zero_offset());
    let projects = self.projects(cx);
    let store = self.store.clone();
    let title = if original.is_some() { tr("Edit automation") } else { tr("New automation") };
    let form = cx.new(|cx| AutomationForm {
      store,
      projects,
      name: cx.new(|cx| InputState::new(window, cx).placeholder(tr("Name")).default_value(name)),
      prompt: cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("What should the agent do each time?")).default_value(prompt)),
      time: cx.new(|cx| InputState::new(window, cx).placeholder("09:00").default_value(time)),
      project,
      agent,
      repeat: !saved.once,
      every,
      weekday,
      advanced: false,
      model: saved.model.clone(),
      effort: saved.effort.clone(),
      same_conversation: saved.same_conversation,
      original,
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).child(form.clone()));
  }

  /// Runs a ready-made automation now, in the chosen project, without saving it.
  fn run_template(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
    let Some((project, agent)) = self.defaults(window, cx) else { return };
    let automation = Automation { name: tr(&template.name).to_string(), project, agent, prompt: template.prompt, ..Default::default() };
    self.run(automation, window, cx);
  }

  /// Starts a run and shows its conversation.
  fn run(&mut self, automation: Automation, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = self.workspace.clone();
    // Deferred, because showing the conversation takes this page off the screen.
    window.defer(cx, move |window, cx| {
      let _ = workspace.update(cx, |workspace, cx| workspace.run_automation_now(automation, window, cx));
    });
  }

  /// Lists the latest runs, the newest first.
  fn show_history(&mut self, automation: &Automation, window: &mut Window, cx: &mut Context<Self>) {
    let title = trf("Runs of “{}”", &[&automation.name]);
    let runs = automation.runs.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
      let palette = colors(cx);
      let rows = runs.iter().rev().map(|run| {
        let when = local(run.started).map_or_else(String::new, |at| at.strftime("%Y-%m-%d %H:%M").to_string());
        let (said, color) = match &run.outcome {
          RunOutcome::Running => (tr("Running…").to_string(), palette.text_secondary),
          RunOutcome::Succeeded => (tr("Succeeded").to_string(), palette.text_secondary),
          RunOutcome::Failed(reason) => (trf("Failed: {reason}", &[&reason]), cx.theme().danger),
        };
        let attempt = if run.attempt > 1 { trf(" (try {})", &[&run.attempt]) } else { String::new() };
        h_flex()
          .gap_3()
          .items_start()
          .child(div().w_32().flex_none().child(Label::new(when)))
          .child(div().flex_1().min_w_0().child(Label::new(format!("{said}{attempt}")).text_color(color)))
      });
      dialog.centered_modal().title(title.clone()).child(v_flex().gap_2().text_size(FONT_SIZE).children(rows))
    });
  }

  /// Asks before an automation is deleted: it cannot be brought back.
  fn confirm_delete(&mut self, automation: &Automation, window: &mut Window, cx: &mut Context<Self>) {
    let (store, id, name) = (self.store.clone(), automation.id.clone(), automation.name.clone());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (store, id) = (store.clone(), id.clone());
      alert
        .centered_modal()
        .title(trf("Delete “{name}”?", &[&name]))
        .description(tr("Its conversations stay. The automation cannot be brought back."))
        .show_cancel(true)
        .on_ok(move |_, _, cx| {
          update_agents(&store, cx, |agents| agents.automations.retain(|other| other.id != id));
          true
        })
    });
  }

  /// One ready-made automation: what it does, with a run now and a schedule button.
  fn template_card(&self, template: Template, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let (run, scheduled) = (template.clone(), template.clone());
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(palette.surface)
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(icon_tile(template.icon.clone(), None, &palette))
          .child(Label::new(tr(&template.name).to_string()).font_weight(FontWeight::MEDIUM)),
      )
      .child(div().flex_1().child(Label::new(tr(&template.description).to_string()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new(SharedString::from(format!("template-run-{}", template.id)))
              .small()
              .outline()
              .icon(Icon::empty().path("icons/play.svg"))
              .label(tr("Run now"))
              .on_click(cx.listener(move |this, _, window, cx| this.run_template(run.clone(), window, cx))),
          )
          .child(
            Button::new(SharedString::from(format!("template-schedule-{}", template.id)))
              .small()
              .ghost()
              .label(tr("Schedule…"))
              .on_click(cx.listener(move |this, _, window, cx| this.edit(None, Some(scheduled.clone()), window, cx))),
          ),
      )
  }

  /// One saved automation as a line of the list.
  fn automation_row(&self, automation: Automation, projects: &[(PathBuf, String)], cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let project = projects.iter().find(|(path, _)| *path == automation.project).map_or(tr("Project not listed"), |(_, name)| name.as_str());
    let id = automation.id.clone();
    let (run, edited, removed) = (automation.clone(), automation.clone(), automation.clone());
    let shown = automation.clone();
    let (store, switched) = (self.store.clone(), automation.id.clone());
    let quiet = |text: String| Label::new(text).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate();
    h_flex()
      .gap_3()
      .px_4()
      .py_2()
      .items_center()
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(automation.name.clone()).font_weight(FontWeight::MEDIUM))
          .child(quiet(project.to_string()))
          // A failure is shown until a later run succeeds, so that a run nobody watched is not missed.
          .children(automation.runs.last().and_then(|run| {
            match &run.outcome {
              RunOutcome::Running => Some(quiet(tr("Running…").to_string())),
              RunOutcome::Failed(reason) => Some(
                Label::new(trf("Last run failed: {reason}", &[&reason]))
                  .text_size(FONT_SIZE_SM)
                  .text_color(cx.theme().danger)
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis(),
              ),
              RunOutcome::Succeeded => None,
            }
          })),
      )
      .child(div().w_32().flex_none().child(quiet(next_run_label(&automation))))
      .child(div().w_24().flex_none().child(quiet(schedule_label(&automation).to_string())))
      .child(
        Button::new(SharedString::from(format!("automation-run-{id}")))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/play.svg"))
          .tooltip(tr("Run now"))
          .on_click(cx.listener(move |this, _, window, cx| this.run(run.clone(), window, cx))),
      )
      .child(
        Button::new(SharedString::from(format!("automation-history-{id}")))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/clock.svg"))
          .tooltip(tr("Run history"))
          .disabled(automation.runs.is_empty())
          .on_click(cx.listener(move |this, _, window, cx| this.show_history(&shown, window, cx))),
      )
      .child(
        Button::new(SharedString::from(format!("automation-edit-{id}")))
          .ghost()
          .small()
          .icon(Icon::empty().path("icons/pencil.svg"))
          .tooltip(tr("Edit"))
          .on_click(cx.listener(move |this, _, window, cx| this.edit(Some(edited.clone()), None, window, cx))),
      )
      .child(
        Button::new(SharedString::from(format!("automation-remove-{id}")))
          .ghost()
          .small()
          .icon(IconName::Delete)
          .tooltip(tr("Delete"))
          .on_click(cx.listener(move |this, _, window, cx| this.confirm_delete(&removed, window, cx))),
      )
      .child(
        // A finished single run has nothing to switch on until it is given a new time.
        Switch::new(SharedString::from(format!("automation-on-{id}")))
          .accessibility_label(tr("Automation enabled"))
          .checked(automation.enabled)
          .when(automation.completed, |switch| switch.tooltip(tr("Edit it to schedule it again")))
          .on_click(move |value, _, cx| {
            let (value, id) = (*value, switched.clone());
            update_agents(&store, cx, |agents| {
              agents.automations.iter_mut().filter(|other| other.id == id && !other.completed).for_each(|other| {
                other.enabled = value;
                // Switching on does not make up for the time it was paused.
                if value {
                  other.skip_missed(since_epoch().as_secs());
                }
              })
            });
          }),
      )
  }
}

// Draw the header, the ready-made automations and the saved ones.
impl Render for AutomationsPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let automations = self.store.preferences(cx).agents.automations;
    let projects = self.projects(cx);
    let active = automations.iter().filter(|automation| automation.enabled).count();
    let query = self.search.read(cx).value().trim().to_lowercase();
    let listed: Vec<Automation> = automations
      .iter()
      .filter(|automation| [&automation.name, &automation.prompt].iter().any(|text| text.to_lowercase().contains(&query)))
      .cloned()
      .collect();
    let header = h_flex()
      .flex_none()
      .flex_wrap()
      .min_h_12()
      .py_2()
      .px_4()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(Label::new(tr("Automations")).font_weight(FontWeight::SEMIBOLD))
      .child(div().flex_1().min_w_0().truncate().text_color(muted).child(trf("{active} scheduled", &[&active])))
      .child(div().w_64().child(soft_input(&self.search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted))))
      .child(
        Button::new("automation-new")
          .small()
          .primary()
          .icon(Icon::empty().path("icons/plus.svg"))
          .label(tr("New"))
          .on_click(cx.listener(|this, _, window, cx| this.edit(None, None, window, cx))),
      );
    let chosen = self.quick_project(&projects, cx);
    let page = cx.entity();
    let in_project = chosen.map(|chosen| {
      let choices = projects.iter().map(|(path, name)| (path.clone(), trf("In {name}", &[&name]).into())).collect();
      choice_button("quick-project", choices, chosen, move |path, cx| {
        page.update(cx, |this, cx| {
          this.project = Some(path);
          cx.notify();
        })
      })
    });
    let cards: Vec<Div> = templates().into_iter().map(|template| self.template_card(template, cx)).collect();
    let rows: Vec<Div> = listed.into_iter().map(|automation| self.automation_row(automation, &projects, cx)).collect();
    let list = if rows.is_empty() {
      let text = if automations.is_empty() { tr("No automations yet. Schedule one above or write your own.") } else { tr("No automation matches.") };
      div().px_3().py_4().text_color(muted).child(Label::new(text))
    } else {
      card(&palette, rows)
    };
    let content = v_flex()
      .gap_2()
      .child(h_flex().items_end().justify_between().child(section_heading(tr("Quick automations"), None, &palette)).children(in_project))
      .child(div().grid().grid_cols(2).gap_2().children(cards))
      .child(section_heading(tr("Your automations"), Some(automations.len().to_string().into()), &palette))
      .child(list)
      .child(
        div().px_3().child(
          Label::new(tr("Automations run while the app is open, in trusted projects. Each run is a conversation you can follow in Activity."))
            .text_size(FONT_SIZE_SM)
            .text_color(palette.text_secondary),
        ),
      );
    v_flex()
      .id("automations-view")
      .test_support()
      .size_full()
      .overflow_hidden()
      .text_size(FONT_SIZE)
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(header)
      .child(
        div()
          .id("automations-body")
          .flex_1()
          .min_h_0()
          .overflow_y_scroll()
          .child(v_flex().w_full().items_center().child(v_flex().w_full().max_w(rems(56.)).px_4().py_3().child(content))),
      )
  }
}
