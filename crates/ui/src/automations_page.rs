//! The Automations page of the rail: the profile's automations in a list, the chosen one's runs beside it, and the dialog that
//! writes one, by hand or from a ready-made task.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Assistant},
  components::{soft_input, CenteredModal as _, MODAL_WIDE},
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
    input::{Input, InputState, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    v_flex, ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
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
  name: String,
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
    trf("automationsPageTodayTime", &[&time])
  } else if today.date().tomorrow().is_ok_and(|tomorrow| tomorrow == next.date()) {
    trf("automationsPageTomorrowTime", &[&time])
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
fn chat_agents(store: &Store, cx: &App) -> Vec<Assistant> {
  enabled(&store.preferences(cx).agents).into_iter().filter(|assistant| !assistant.chat.is_empty()).collect()
}

/// A quiet button with an icon that opens a menu of choices, each a value and the words shown for it. The chosen one is ticked.
fn choice_button<T: Clone + PartialEq + 'static>(
  id: &'static str,
  icon: &'static str,
  choices: Vec<(T, SharedString)>,
  current: T,
  choose: impl Fn(T, &mut App) + Clone + 'static,
) -> impl IntoElement {
  let label = choices.iter().find(|(value, _)| *value == current).map(|(_, label)| label.clone()).unwrap_or_default();
  Button::new(id).small().ghost().icon(Icon::empty().path(icon)).label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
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

  /// Fills the name, the instructions and the frequency from a ready-made task.
  fn apply(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
    self.name.update(cx, |name, cx| name.set_value(tr(&template.name).to_string(), window, cx));
    self.prompt.update(cx, |prompt, cx| prompt.set_value(template.prompt, window, cx));
    (self.repeat, self.every) = (true, template.every);
    cx.notify();
  }

  /// The frequency, the day and the time, each only when it means something for the choice before it.
  fn render_schedule(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    // A single run and the three periods are one choice; none stands for the single run.
    let choices = std::iter::once((None, SharedString::from(tr("automationsPageOnce"))))
      .chain(Every::ALL.into_iter().map(|every| (Some(every), tr(every.label()).into())))
      .collect();
    let set = Self::setter(cx, |this, value: Option<Every>| {
      this.repeat = value.is_some();
      this.every = value.unwrap_or(this.every);
    });
    let mut controls = vec![choice_button("automation-every", "icons/clock.svg", choices, self.repeat.then_some(self.every), set).into_any_element()];
    if self.repeat && self.every == Every::Week {
      let days = (0..).zip(WEEKDAYS).map(|(day, name)| (day, tr(name).into())).collect();
      let set = Self::setter(cx, |this, value| this.weekday = value);
      controls.push(choice_button("automation-weekday", "icons/calendar-clock.svg", days, self.weekday, set).into_any_element());
    }
    if !self.repeat || self.every != Every::Hour {
      controls.push(div().w_20().child(soft_input(&self.time, cx).small()).into_any_element());
    }
    controls
  }

  /// Keeps the written automation and closes the dialog.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_string();
    let prompt = self.prompt.read(cx).value().trim().to_string();
    if name.is_empty() || prompt.is_empty() {
      window.push_notification(crate::failure(tr("automationsPageGiveTheAutomationANameAnd")), cx);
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
          window.push_notification(crate::failure(tr("automationsPageWriteTheTimeAsHoursAnd")), cx);
          return;
        };
        let weekday = (self.repeat && every == Every::Week).then_some(self.weekday);
        Automation::first_run(now.as_secs(), hour, minute, weekday, &TimeZone::system())
      };
      let Some(first) = first else {
        window.push_notification(crate::failure(tr("automationsPageCouldNotWorkOutTheFirst")), cx);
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

// Draw the title and the instructions as one open sheet, with everything else in a bar under them.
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
    let form = cx.entity();
    let template =
      Button::new("automation-template").small().outline().label(tr("automationsPageUseTemplate")).native_dropdown_menu(move |mut menu, _, _| {
        for template in templates() {
          let form = form.clone();
          menu = menu.item(PopupMenuItem::new(tr(&template.name).to_string()).on_click(move |_, window, cx| {
            form.update(cx, |this, cx| this.apply(template.clone(), window, cx));
          }));
        }
        menu
      });
    let close = Button::new("automation-close")
      .small()
      .ghost()
      .icon(IconName::Close)
      .accessibility_label(tr("commonClose"))
      .on_click(|_, window, cx| window.close_dialog(cx));
    let header = h_flex()
      .gap_2()
      .items_center()
      .child(div().flex_1().min_w_0().child(Input::new(&self.name).appearance(false).text_lg()))
      .child(template)
      .child(close);
    // Only a repeating automation has earlier runs to go on from.
    let same = self.repeat.then(|| {
      let set = Self::setter(cx, |this, value| this.same_conversation = value);
      Checkbox::new("automation-same")
        .label(tr("automationsPageKeepOneConversation"))
        .checked(self.same_conversation)
        .on_click(move |value, _, cx| set(*value, cx))
    });
    let save = if self.original.is_some() { tr("commonSave") } else { tr("automationsPageCreate") };
    let actions = h_flex()
      .gap_2()
      .ml_auto()
      .child(Button::new("automation-cancel").small().ghost().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
      .child(Button::new("automation-save").small().primary().label(save).on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
    let bar = h_flex()
      .flex_wrap()
      .gap_1()
      .items_center()
      .child(project)
      .child(agent)
      .child(model)
      .child(effort)
      .children(self.render_schedule(cx))
      .child(actions);
    v_flex()
      .gap_3()
      .text_size(FONT_SIZE)
      .child(header)
      .child(Textarea::new(&self.prompt).appearance(false).h(rems(14.)))
      .child(v_flex().gap_3().pt_3().border_t_1().border_color(palette.border).children(same).child(bar))
  }
}

/// The content of the page.
pub(crate) struct AutomationsPage {
  store: Store,
  workspace: WeakEntity<Workspace>,
  /// The id of the automation whose runs are shown; none, or one that was deleted, shows the introduction.
  selected: Option<String>,
  _subscriptions: Vec<Subscription>,
}

impl AutomationsPage {
  /// Makes the page. It redraws when the settings change, as when a run was started or another window edited the list.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
    let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
    Self { store: Store(model), workspace, selected: None, _subscriptions: subscriptions }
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
      window.push_notification(crate::failure(tr("automationsPageAddAProjectAndTurnOn")), cx);
    }
    defaults
  }

  /// Opens the dialog for a new automation, or for changing a saved one.
  fn edit(&mut self, original: Option<Automation>, window: &mut Window, cx: &mut Context<Self>) {
    let (project, agent) = match &original {
      Some(automation) => (automation.project.clone(), automation.agent.clone()),
      None => match self.defaults(window, cx) {
        Some(defaults) => defaults,
        None => return,
      },
    };
    let saved = original.clone().unwrap_or_default();
    // The time and the day shown are those of the next run.
    let next = original.as_ref().and_then(|automation| local(automation.next_run()));
    let time = next.as_ref().map_or_else(|| "09:00".to_string(), |next| next.strftime("%H:%M").to_string());
    let weekday = next.as_ref().map_or(0, |next| next.weekday().to_monday_zero_offset());
    let projects = self.projects(cx);
    let store = self.store.clone();
    let form = cx.new(|cx| AutomationForm {
      store,
      projects,
      name: cx.new(|cx| InputState::new(window, cx).placeholder(tr("automationsPageAutomationTitle")).default_value(saved.name.clone())),
      prompt: cx
        .new(|cx| TextareaState::new(window, cx).placeholder(tr("automationsPageWhatShouldTheAgentDoEach")).default_value(saved.prompt.clone())),
      time: cx.new(|cx| InputState::new(window, cx).placeholder("09:00").default_value(time)),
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
    // The form draws its own header, so that the title field and its buttons share one line.
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().width(MODAL_WIDE).close_button(false).child(form.clone()));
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
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (store, id) = (store.clone(), id.clone());
      alert
        .centered_modal()
        .title(trf("automationsPageDeleteName", &[&name]))
        .description(tr("automationsPageItsConversationsStayTheAutomationCannot"))
        .show_cancel(true)
        .on_ok(move |_, _, cx| {
          update_agents(&store, cx, |agents| agents.automations.retain(|other| other.id != id));
          true
        })
    });
  }

  /// One saved automation in the list: its name, and under it when it runs next or what went wrong.
  fn list_item(&self, automation: &Automation, selected: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let id = automation.id.clone();
    // A failure is shown until a later run succeeds, so that a run nobody watched is not missed.
    let (state, color) = match automation.runs.last().map(|run| &run.outcome) {
      Some(RunOutcome::Running) => (tr("automationsPageRunning").to_string(), palette.text_secondary),
      Some(RunOutcome::Failed(_)) => (tr("automationsPageLastRunFailed").to_string(), cx.theme().danger),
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
        this.selected = Some(id.clone());
        cx.notify();
      }))
  }

  /// The left column: the heading, the button for a new automation and the saved ones.
  fn render_list(&self, automations: &[Automation], palette: &Colors, cx: &mut Context<Self>) -> impl IntoElement {
    let new = Button::new("automation-new")
      .ghost()
      .small()
      .w_full()
      .justify_start()
      .icon(Icon::empty().path("icons/plus.svg"))
      .label(tr("automationsPageNewAutomation"))
      .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)));
    let items: Vec<AnyElement> = automations
      .iter()
      .map(|automation| self.list_item(automation, self.selected.as_ref() == Some(&automation.id), cx).into_any_element())
      .collect();
    let none = items.is_empty().then(|| div().py_6().text_center().text_color(palette.text_secondary).child(tr("automationsPageNoAutomationsYet")));
    v_flex()
      .w_64()
      .flex_none()
      .h_full()
      .border_r_1()
      .border_color(palette.border)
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
          .description(EmptyDescription::new().child(tr("automationsPagePickAnAutomationInTheList"))),
      )
      .child(
        Button::new("automation-new-empty")
          .small()
          .primary()
          .label(tr("automationsPageNewAutomation"))
          .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
      )
      // Said here, where someone about to schedule their first one reads it.
      .child(div().text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary).child(tr("automationsPageAutomationsRunWhileTheAppIs")))
      .into_any_element()
  }

  /// The chosen automation: what it is, what can be done with it, and its latest runs, the newest first.
  fn render_detail(&self, automation: Automation, projects: &[(PathBuf, String)], cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let project =
      projects.iter().find(|(path, _)| *path == automation.project).map_or(tr("automationsPageProjectNotListed"), |(_, name)| name.as_str());
    let facts = format!("{project} · {} · {}", tr(schedule_label(&automation)), next_run_label(&automation));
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
          .accessibility_label(tr("automationsPageAutomationEnabled"))
          .checked(automation.enabled)
          .when(automation.completed, |switch| switch.tooltip(tr("automationsPageEditItToScheduleItAgain")))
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
        RunOutcome::Failed(reason) => (trf("automationsPageFailedReason", &[&reason]), cx.theme().danger),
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
    let never = automation.runs.is_empty().then(|| div().py_4().text_color(palette.text_secondary).child(tr("automationsPageNoRunsYet")));
    v_flex()
      .size_full()
      .child(header)
      .child(v_flex().id("automation-runs").flex_1().min_h_0().overflow_y_scroll().px_4().children(runs).children(never))
      .into_any_element()
  }
}

// Draw the list at the left and, beside it, the chosen automation or the introduction.
impl Render for AutomationsPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let automations = self.store.preferences(cx).agents.automations;
    let projects = self.projects(cx);
    let chosen = automations.iter().find(|automation| self.selected.as_ref() == Some(&automation.id)).cloned();
    let list = self.render_list(&automations, &palette, cx);
    let main = match chosen {
      Some(automation) => self.render_detail(automation, &projects, cx),
      None => self.render_introduction(cx),
    };
    h_flex()
      .id("automations-view")
      .test_support()
      .size_full()
      .items_start()
      .overflow_hidden()
      .text_size(FONT_SIZE)
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(list)
      .child(div().flex_1().min_w_0().h_full().child(main))
  }
}
