//! Settings, Agents: the coding agents with a switch each, how a new conversation starts, and one agent's own defaults and
//! command line.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  assistants::{assistants, configured, Assistant, Choice},
  components::soft_input,
  components::{segmented, Segment},
  settings::{SettingsModel, Store},
  settings_window::{card, group, row},
  theme::{colors, Colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    v_flex, Icon, IconName, Sizable as _,
  },
  *,
};
use std::rc::Rc;
use std::{collections::HashSet, process::Command};
use ws_conversation::Start;
use ws_storage::{AgentPreferences, AgentProvider};

/// Prints which of the programs given to it are on the PATH.
const INSTALLED: &str = include_str!("../scripts/installed.sh");

/// The permission modes offered for new conversations; the first leaves it to the agent.
const MODES: [(&str, &str); 5] = [("Agent's settings", ""), ("Ask", "Ask"), ("Edits", "Accept edits"), ("Auto", "Auto"), ("Full", "Full")];

/// A text of one agent that is typed on its page.
#[derive(Clone, Copy)]
enum Field {
  Label,
  Command,
  PromptFlag,
  ResumeFlag,
}

impl Field {
  /// Every field, in the order of the inputs.
  const ALL: [Self; 4] = [Self::Label, Self::Command, Self::PromptFlag, Self::ResumeFlag];

  /// Where the field's text is kept.
  fn of(self, provider: &mut AgentProvider) -> &mut String {
    match self {
      Self::Label => &mut provider.label,
      Self::Command => &mut provider.command,
      Self::PromptFlag => &mut provider.prompt_flag,
      Self::ResumeFlag => &mut provider.resume_flag,
    }
  }
}

/// The agent whose page is open, with the boxes its texts are typed in.
struct Detail {
  id: String,
  inputs: Vec<Entity<InputState>>,
  _subscriptions: Vec<Subscription>,
}

/// The content of the Agents page.
pub(crate) struct AgentSettings {
  store: Store,
  detail: Option<Detail>,
  /// The programs found on the PATH; `None` while they are looked up.
  installed: Option<HashSet<String>>,
  show_missing: bool,
  _lookup: Option<Task<()>>,
}

/// The file the shells read the accounts in use from.
pub(crate) fn accounts_file() -> std::path::PathBuf {
  ws_storage::data_dir().join("shell-integration").join("accounts")
}

/// The variable and chosen folder of every agent that can move its sign-in.
pub(crate) fn chosen_accounts(preferences: &AgentPreferences) -> Vec<(String, Option<String>)> {
  let assistants = crate::assistants::configured(preferences);
  let variables = assistants.iter().filter_map(|assistant| Some((assistant.id.as_str(), assistant.account.as_ref()?.variable.as_str())));
  crate::terminal_accounts::chosen(preferences, variables)
}

/// What goes in front of a typed command so that it runs on the agent's own sign-in although the terminal carries an added
/// account: the value the app itself was started with, or no variable at all. Empty while no added account is in use.
pub(crate) fn own_sign_in_prefix(preferences: &AgentPreferences, agent: &str, variable: &str) -> String {
  if preferences.selected_account(agent).is_none() {
    return String::new();
  }
  match std::env::var(variable) {
    Ok(folder) => format!("{variable}={} ", crate::assistants::quoted(&folder)),
    Err(_) => format!("env -u {variable} "),
  }
}

/// Change the choices about agents and tell the windows.
pub(crate) fn update_agents(store: &Store, cx: &mut App, change: impl FnOnce(&mut AgentPreferences)) {
  store.update(cx, |preferences| change(&mut preferences.agents));
  // Open shells read the account in use from this file before their next command. A failure leaves them on the earlier account,
  // and the next terminal that starts writes the file again and says so.
  let chosen = chosen_accounts(&store.preferences(cx).agents);
  if let Err(error) = crate::terminal_accounts::write(&accounts_file(), &chosen) {
    eprintln!("Could not pass the account in use to the terminals: {error}");
  }
}

impl AgentSettings {
  /// Makes the page and looks up which agents are installed.
  pub(crate) fn new(model: Entity<SettingsModel>, cx: &mut Context<Self>) -> Self {
    let mut this = Self { store: Store(model), detail: None, installed: None, show_missing: false, _lookup: None };
    this.look_up(cx);
    this
  }

  /// Asks the login shell which agents are on its PATH, off the interface thread.
  fn look_up(&mut self, cx: &mut Context<Self>) {
    let mut arguments = vec!["-c".to_string(), INSTALLED.to_string(), "installed".to_string()];
    arguments.extend(configured(&self.store.preferences(cx).agents).into_iter().map(|assistant| assistant.program));
    let (shell, words) = Start::login_shell("sh", &arguments);
    let work = cx.background_executor().spawn(async move {
      let output = Command::new(shell).args(words).output().ok()?;
      Some(String::from_utf8_lossy(&output.stdout).lines().map(str::to_owned).collect::<HashSet<_>>())
    });
    self._lookup = Some(cx.spawn(async move |this, cx| {
      let found = work.await.unwrap_or_default();
      let _ = this.update(cx, |this, cx| {
        this.installed = Some(found);
        cx.notify();
      });
    }));
  }

  /// Opens one agent's page, with its texts in the boxes.
  fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let agents = self.store.preferences(cx).agents;
    let Some(builtin) = assistants().into_iter().find(|assistant| assistant.id == id) else { return };
    let mut provider = agents.provider(&id);
    let mut inputs = Vec::new();
    let mut subscriptions = Vec::new();
    for field in Field::ALL {
      // An empty box shows what is used when nothing is typed.
      let hint = match field {
        Field::Label => builtin.name.clone(),
        Field::Command => builtin.program.clone(),
        Field::PromptFlag => builtin.prompt_flag.clone().unwrap_or_default(),
        Field::ResumeFlag => builtin.resume_flag.clone().unwrap_or_default(),
      };
      let value = field.of(&mut provider).clone();
      let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value));
      let id = id.clone();
      subscriptions.push(cx.subscribe(&input, move |this: &mut Self, input, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          let value = input.read(cx).value().to_string();
          let id = id.clone();
          update_agents(&this.store, cx, |agents| *field.of(agents.providers.entry(id).or_default()) = value);
        }
      }));
      inputs.push(input);
    }
    self.detail = Some(Detail { id, inputs, _subscriptions: subscriptions });
    cx.notify();
  }

  /// Back to the list, looking the programs up again in case a command changed.
  fn close(&mut self, cx: &mut Context<Self>) {
    self.detail = None;
    self.look_up(cx);
    cx.notify();
  }

  /// A menu button that picks one of a few names; the empty name is the agent's own choice.
  fn pick(&self, id: &'static str, choices: &[Choice], current: &str, set: impl Fn(&mut AgentPreferences, String) + Clone + 'static) -> AnyElement {
    let names: Vec<String> = std::iter::once(String::new()).chain(choices.iter().map(|choice| choice.name.clone())).collect();
    // A choice is listed by what it is called, and kept by its name.
    let titles: Vec<(String, String)> =
      choices.iter().map(|choice| (choice.name.clone(), choice.title.clone().unwrap_or_else(|| choice.name.clone()))).collect();
    let shown = move |name: &str| {
      let title = titles.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, title)| title.clone());
      title.unwrap_or_else(|| tr("agentSettingsAgentDefault").to_string())
    };
    let label = shown(current);
    let (current, store) = (current.to_string(), self.store.clone());
    Button::new(id)
      .small()
      .outline()
      .label(label)
      .dropdown_caret(true)
      .native_dropdown_menu(move |mut menu, _, _| {
        for name in &names {
          let (store, set, value) = (store.clone(), set.clone(), name.clone());
          menu = menu.item(
            PopupMenuItem::new(shown(name))
              .checked(*name == current)
              .on_click(move |_, _, cx| update_agents(&store, cx, |agents| set(agents, value.clone()))),
          );
        }
        menu
      })
      .into_any_element()
  }

  /// The icon, name and state of an agent at the left of its row.
  fn identity(assistant: &Assistant, state: &'static str, default: bool, palette: &Colors) -> Div {
    h_flex()
      .gap_3()
      .flex_1()
      .min_w_0()
      .items_center()
      .child(div().flex_none().p_2().rounded_md().bg(palette.surface_alt).child(Icon::empty().path("icons/bot.svg").size_4()))
      .child(
        v_flex()
          .min_w_0()
          .child(h_flex().gap_2().child(Label::new(assistant.name.clone()).font_weight(FontWeight::MEDIUM)).when(default, |title| {
            title.child(div().px_1p5().rounded_md().bg(palette.surface_alt).text_size(FONT_SIZE_SM).child(tr("commonDefault")))
          }))
          .child(Label::new(state).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      )
  }

  /// The row of an installed agent: switch, menu and the way to its page.
  fn provider_row(&self, assistant: &Assistant, default: bool, agents: &AgentPreferences, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let id = assistant.id.clone();
    let off = agents.provider(&id).disabled;
    let state = if assistant.chat.is_empty() { tr("agentSettingsRunsInATerminal") } else { tr("agentSettingsChatAndTerminal") };
    let store = self.store.clone();
    let toggle = {
      let (store, id) = (store.clone(), id.clone());
      Switch::new(SharedString::from(format!("agent-on-{id}")))
        .accessibility_label(trf("agentSettingsEnable", &[&assistant.name]))
        .checked(!off)
        .on_click(move |value, _, cx| {
          let (value, id) = (*value, id.clone());
          update_agents(&store, cx, |agents| agents.providers.entry(id).or_default().disabled = !value);
        })
    };
    let page = cx.entity();
    let menu = {
      let (store, id, page) = (store.clone(), id.clone(), page.clone());
      Button::new(SharedString::from(format!("agent-menu-{id}")))
        .tooltip(tr("agentSettingsAgentActions"))
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .native_dropdown_menu(move |menu, _, _| {
          let (make, flip, open) = ((store.clone(), id.clone()), (store.clone(), id.clone()), (page.clone(), id.clone()));
          menu
            .item(PopupMenuItem::new(tr("agentSettingsMakeDefault")).disabled(default || off).on_click(move |_, _, cx| {
              let id = make.1.clone();
              update_agents(&make.0, cx, |agents| agents.default_agent = id);
            }))
            .item(PopupMenuItem::new(if off { tr("commonEnable") } else { tr("commonDisable") }).on_click(move |_, _, cx| {
              let id = flip.1.clone();
              update_agents(&flip.0, cx, |agents| agents.providers.entry(id).or_default().disabled = !off);
            }))
            .separator()
            .item(
              PopupMenuItem::new(tr("commonSettings"))
                .on_click(move |_, window, cx| open.0.update(cx, |this, cx| this.open(open.1.clone(), window, cx))),
            )
        })
    };
    let open = Button::new(SharedString::from(format!("agent-open-{id}")))
      .tooltip(tr("agentSettingsAgentSettings"))
      .ghost()
      .small()
      .icon(IconName::ChevronRight)
      .on_click(cx.listener(move |this, _, window, cx| this.open(id.clone(), window, cx)));
    h_flex().gap_3().px_4().py_3().items_center().child(Self::identity(assistant, state, default, &palette)).child(toggle).child(menu).child(open)
  }

  /// The list of agents and how a new conversation starts.
  fn list(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let agents = self.store.preferences(cx).agents;
    let all = configured(&agents);
    let found = |assistant: &&Assistant| self.installed.as_ref().is_none_or(|installed| installed.contains(&assistant.program));
    let present: Vec<&Assistant> = all.iter().filter(found).collect();
    let missing: Vec<&Assistant> = all.iter().filter(|assistant| !found(assistant)).collect();
    let usable: Vec<&Assistant> = present.iter().copied().filter(|assistant| !agents.provider(&assistant.id).disabled).collect();
    // The one a new conversation starts with: the chosen one while it can be used, else the first.
    let default = usable.iter().find(|assistant| assistant.id == agents.default_agent).or_else(|| usable.first()).copied();
    let default_id = default.map(|assistant| assistant.id.clone()).unwrap_or_default();
    let mut rows: Vec<Div> = present.iter().map(|assistant| self.provider_row(assistant, assistant.id == default_id, &agents, cx)).collect();
    if !missing.is_empty() {
      let chevron = if self.show_missing { IconName::ChevronDown } else { IconName::ChevronRight };
      rows.push(div().px_2().py_1().child(
        Button::new("agents-missing").ghost().small().icon(chevron).label(trf("agentSettingsNotInstalled", &[&missing.len()])).on_click(cx.listener(
          |this, _, _, cx| {
            this.show_missing = !this.show_missing;
            cx.notify();
          },
        )),
      ));
      if self.show_missing {
        for assistant in &missing {
          let id = assistant.id.clone();
          rows.push(
            h_flex()
              .gap_3()
              .px_4()
              .py_3()
              .items_center()
              .child(Self::identity(assistant, tr("agentSettingsNotFoundOnYourLoginPath"), false, &palette))
              .child(
                Button::new(SharedString::from(format!("agent-command-{id}")))
                  .small()
                  .outline()
                  .label(tr("agentSettingsSetCommand"))
                  .on_click(cx.listener(move |this, _, window, cx| this.open(id.clone(), window, cx))),
              ),
          );
        }
      }
    }

    let choices: Vec<(String, String)> = usable.iter().map(|assistant| (assistant.id.clone(), assistant.name.clone())).collect();
    let store = self.store.clone();
    let current = default_id.clone();
    let default_picker = Button::new("default-agent")
      .small()
      .outline()
      .label(default.map_or_else(|| tr("agentSettingsNone").to_string(), |assistant| assistant.name.clone()))
      .dropdown_caret(true)
      .native_dropdown_menu(move |mut menu, _, _| {
        for (id, name) in &choices {
          let (store, id) = (store.clone(), id.clone());
          menu = menu.item(PopupMenuItem::new(name.clone()).checked(current == id).on_click(move |_, _, cx| {
            let id = id.clone();
            update_agents(&store, cx, |agents| agents.default_agent = id);
          }));
        }
        menu
      });
    let mode_store = self.store.clone();
    let chosen = MODES.iter().position(|(_, value)| agents.mode == *value).unwrap_or(0);
    let icons = ["icons/settings-2.svg", "icons/hand.svg", "icons/pencil.svg", "icons/wand-sparkles.svg", "icons/shield-alert.svg"];
    let segments = MODES.iter().zip(icons).map(|((label, _), icon)| Segment { label: tr(label), icon }).collect();
    let pick = Rc::new(move |position: usize, cx: &mut App| {
      let value = MODES[position].1;
      update_agents(&mode_store, cx, |agents| agents.mode = value.to_string())
    });
    // Five named choices are wider than the space beside their explanation, so they take a row of their own under it.
    let mode = v_flex()
      .gap_2()
      .px_4()
      .py_3()
      .child(
        v_flex()
          .gap_0p5()
          .child(Label::new(tr("agentSettingsPermissionMode")).font_weight(FontWeight::MEDIUM))
          .child(Label::new(tr("agentSettingsAgentsSettingsUsesTheAgentsOwn")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      )
      .child(segmented("agent-mode", segments, chosen, pick, cx));
    let (plan_store, chat_store) = (self.store.clone(), self.store.clone());
    let sessions = card(
      &palette,
      vec![
        row(tr("agentSettingsDefaultAgent"), tr("agentSettingsStartsNewConversations"), default_picker, &palette),
        mode,
        row(
          tr("agentSettingsStartInPlanMode"),
          tr("agentSettingsForAgentsThatHaveAPlan"),
          Switch::new("agent-plan")
            .accessibility_label(tr("agentSettingsStartInPlanMode"))
            .checked(agents.plan)
            .on_click(move |value, _, cx| update_agents(&plan_store, cx, |agents| agents.plan = *value)),
          &palette,
        ),
        row(
          tr("agentSettingsStartAsAChat"),
          tr("agentSettingsOffRunsEveryAgentInA"),
          Switch::new("agent-chat")
            .accessibility_label(tr("agentSettingsStartAsAChat"))
            .checked(agents.chat)
            .on_click(move |value, _, cx| update_agents(&chat_store, cx, |agents| agents.chat = *value)),
          &palette,
        ),
      ],
    );
    v_flex().gap_6().child(group(tr("agentSettingsProviders"), card(&palette, rows))).child(group(tr("agentSettingsNewSessions"), sessions))
  }

  /// One agent's switch, defaults and command line.
  fn detail(&self, detail: &Detail, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let agents = self.store.preferences(cx).agents;
    let Some(assistant) = configured(&agents).into_iter().find(|assistant| assistant.id == detail.id) else { return v_flex() };
    let provider = agents.provider(&detail.id);
    let back = h_flex()
      .gap_2()
      .items_center()
      .child(
        Button::new("agents-back")
          .ghost()
          .small()
          .icon(IconName::ChevronLeft)
          .label(tr("commonAgents"))
          .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
      )
      .child(Label::new(assistant.name.clone()).font_weight(FontWeight::SEMIBOLD));
    let (store, id) = (self.store.clone(), detail.id.clone());
    let enabled = card(
      &palette,
      vec![row(
        tr("commonEnabled"),
        tr("agentSettingsOffHidesItFromNewConversations"),
        Switch::new("agent-enabled").accessibility_label(tr("commonEnabled")).checked(!provider.disabled).on_click(move |value, _, cx| {
          let (value, id) = (*value, id.clone());
          update_agents(&store, cx, |agents| agents.providers.entry(id).or_default().disabled = !value);
        }),
        &palette,
      )],
    );
    // A text row: the name and what it does over its box.
    let text = |at: usize, title: &'static str, description: &'static str| {
      v_flex()
        .gap_1()
        .px_4()
        .py_3()
        .child(Label::new(title).font_weight(FontWeight::MEDIUM))
        .child(Label::new(description).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
        .children(detail.inputs.get(at).map(|input| soft_input(input, cx)))
    };
    let mut defaults = vec![text(0, tr("agentSettingsLabel"), tr("agentSettingsReplacesTheBuiltInName"))];
    if !assistant.models.is_empty() {
      let id = detail.id.clone();
      let pick = self
        .pick("agent-model", &assistant.models, &provider.model, move |agents, value| agents.providers.entry(id.clone()).or_default().model = value);
      defaults.push(row(tr("commonModel"), tr("agentSettingsWhatNewConversationsAskFor"), pick, &palette));
    }
    if !assistant.efforts.is_empty() {
      let id = detail.id.clone();
      let pick = self.pick("agent-effort", &assistant.efforts, &provider.effort, move |agents, value| {
        agents.providers.entry(id.clone()).or_default().effort = value
      });
      defaults.push(row(tr("agentSettingsEffort"), tr("agentSettingsHowHardTheModelThinks"), pick, &palette));
    }
    let launch = vec![
      text(1, tr("commonCommand"), tr("agentSettingsProgramNameOrPathFoundOn")),
      text(2, tr("agentSettingsPromptArgument"), tr("agentSettingsTheOptionTheFirstMessageIs")),
      text(3, tr("agentSettingsResumeArgument"), tr("agentSettingsGoesBeforeASessionsIdTo")),
    ];
    v_flex()
      .gap_6()
      .child(back)
      .child(enabled)
      .child(group(tr("agentSettingsDefaults"), card(&palette, defaults)))
      .child(group(tr("agentSettingsLaunch"), card(&palette, launch)))
  }
}

// Draw the list, or the page of the agent that was opened.
impl Render for AgentSettings {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    match &self.detail {
      Some(detail) => self.detail(detail, cx),
      None => self.list(cx),
    }
  }
}
