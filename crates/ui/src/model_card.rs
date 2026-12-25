//! The menus of a message box's buttons. The model button offers the reasoning level and the model, each opening beside the menu: the
//! models with the favorites and assistants in a rail and a search. The permissions button says how much may be done without asking.

use crate::strings::tr;
use crate::{
  assistants::Choice,
  message_box::{chip, float_box, menu_row},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    popover::Popover,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;

/// The models of one assistant, as the card offers them.
#[derive(Clone)]
pub(crate) struct AgentModels {
  pub id: String,
  pub name: String,
  /// The assistant's logo, as an asset path.
  pub icon: Option<String>,
  pub models: Vec<Choice>,
}

/// Which list of models the card shows.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Tab {
  Favorites,
  Agent(String),
}

/// The two things the menu of the model button opens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
  Effort,
  Model,
}

/// What is open inside the card. The owner of the button keeps it, so that it survives drawing the card again.
#[derive(Clone, Default)]
pub(crate) struct CardView {
  /// The list the user went to; `None` is the list of the chosen assistant.
  pub tab: Option<Tab>,
  /// What is open beside the menu.
  pub section: Option<Section>,
  /// The further models are listed too.
  pub more: bool,
}

/// What the card shows: the assistants to choose from and what is chosen. `None` is the assistant's own default.
#[derive(Clone)]
pub(crate) struct Options {
  /// The assistants in the rail; a conversation offers only its own.
  pub agents: Vec<AgentModels>,
  /// The id of the chosen assistant.
  pub current: String,
  /// The reasoning levels and permission modes of the chosen assistant.
  pub efforts: Vec<Choice>,
  pub modes: Vec<Choice>,
  pub model: Option<String>,
  pub effort: Option<String>,
  pub mode: Option<String>,
  /// The name the assistant reports for its model, shown while none is chosen.
  pub reported: String,
  /// The starred models, as [`favorite_key`] writes them.
  pub favorites: Vec<String>,
  /// The field that filters the models while the card is open.
  pub search: Entity<InputState>,
  pub view: CardView,
  /// More assistants can be set up from the rail.
  pub can_add: bool,
}

/// What the user did in the card.
pub(crate) enum CardAction {
  /// A model was chosen; it may belong to another assistant than the current one.
  Model {
    agent: String,
    name: Option<String>,
  },
  Effort(Option<String>),
  Mode(Option<String>),
  Show(Tab),
  /// Open the reasoning levels or the models beside the menu.
  Open(Section),
  /// List the further models too.
  ShowMore,
  /// Star a model, or take its star away.
  Favorite(String),
  /// Open the page where assistants are set up.
  AddAgent,
}

/// The callback that applies what was done in the card.
pub(crate) type OnAction = Rc<dyn Fn(CardAction, &mut Window, &mut App)>;

/// How a starred model is written in the preferences.
pub(crate) fn favorite_key(agent: &str, model: &str) -> String {
  format!("{agent}/{model}")
}

/// Stars the model of this key, or takes its star away.
pub(crate) fn toggle_favorite(favorites: &mut Vec<String>, key: String) {
  match favorites.iter().position(|favorite| favorite == &key) {
    Some(at) => {
      favorites.remove(at);
    }
    None => favorites.push(key),
  }
}

/// The logo of an assistant: its own in the accent color, else a plain mark in a quiet one.
pub(crate) fn agent_icon(icon: Option<&str>, cx: &App) -> Icon {
  let color = if icon.is_some_and(|icon| icon.starts_with("assistants/")) { cx.theme().warning } else { cx.theme().muted_foreground };
  Icon::empty().path(icon.unwrap_or("icons/bot.svg").to_string()).text_color(color)
}

/// The icon of a permission mode: how much the assistant may do, from asking first to doing everything.
fn mode_icon(name: Option<&str>) -> &'static str {
  match name.unwrap_or_default().to_lowercase().as_str() {
    "ask" => "icons/lock.svg",
    "auto" => "icons/shield-check.svg",
    "accept edits" => "icons/pencil.svg",
    "plan" => "icons/list-checks.svg",
    "full" => "icons/shield-off.svg",
    _ => "icons/shield.svg",
  }
}

/// What a permission mode is called and what it means; `None` is the assistant's own setting.
fn mode_text(modes: &[Choice], name: Option<&str>) -> (SharedString, SharedString) {
  let Some(choice) = name.and_then(|name| modes.iter().find(|choice| choice.name == name)) else {
    return (tr("commonDefault").into(), tr("modelCardBehaveSet").into());
  };
  (tr(choice.title.as_ref().unwrap_or(&choice.name)).to_string().into(), tr(choice.description.as_deref().unwrap_or_default()).to_string().into())
}

/// The button that names the current permissions, and above it the list of them with what each means.
pub(crate) fn permissions_button(id: &'static str, options: Options, on_action: OnAction, cx: &App) -> AnyElement {
  // A mode that acts without asking stands out from the quiet ones.
  let unrestricted = crate::assistants::unrestricted(&options.modes, options.mode.as_deref());
  let color = if unrestricted { cx.theme().warning } else { cx.theme().foreground };
  let (title, _) = mode_text(&options.modes, options.mode.as_deref());
  let trigger = chip(Button::new(id), cx)
    .icon(Icon::empty().path(mode_icon(options.mode.as_deref())).text_color(color))
    .label(title)
    .text_color(color)
    .child(Icon::new(IconName::ChevronDown).size_3().text_color(cx.theme().muted_foreground));
  Popover::new(SharedString::from(format!("{id}-popover")))
    .anchor(Anchor::BottomLeft)
    .appearance(false)
    .trigger(trigger)
    .content(move |_, _, cx| {
      let names = std::iter::once(None).chain(options.modes.iter().map(|mode| Some(mode.name.clone())));
      let rows: Vec<_> = names
        .map(|name| {
          let (title, meaning) = mode_text(&options.modes, name.as_deref());
          let tint = if crate::assistants::unrestricted(&options.modes, name.as_deref()) { cx.theme().warning } else { cx.theme().foreground };
          let row = menu_row(
            format!("pick-mode-{}", name.as_deref().unwrap_or_default()),
            Icon::empty().path(mode_icon(name.as_deref())).text_color(tint),
            title,
            meaning,
            options.mode == name,
            cx,
          )
          .test_support();
          let on_action = on_action.clone();
          row.on_click(cx.listener(move |menu, _, window, cx| {
            menu.dismiss(window, cx);
            on_action(CardAction::Mode(name.clone()), window, cx);
          }))
        })
        .collect();
      float_box(cx).w_72().text_size(FONT_SIZE_SM).children(rows)
    })
    .into_any_element()
}

/// The rail: favorites, every assistant and, where more can be set up, a plus at the bottom.
fn rail(options: &Options, tab: &Tab, on_action: &OnAction, cx: &App) -> Div {
  let palette = colors(cx);
  // One entry of the rail, marked with a bar at its right edge while its list is shown.
  let entry = |id: SharedString, icon: Icon, title: SharedString, target: Tab| {
    let shown = *tab == target;
    let on_action = on_action.clone();
    div()
      .relative()
      .child(
        Button::new(id)
          .ghost()
          .size_7()
          .cursor_pointer()
          .when(shown, |button| button.bg(palette.selected))
          .icon(icon)
          .tooltip(title)
          .on_click(move |_, window, cx| on_action(CardAction::Show(target.clone()), window, cx)),
      )
      .children(shown.then(|| div().absolute().right_0().top_1p5().bottom_1p5().w_0p5().rounded_full().bg(cx.theme().primary)))
  };
  let favorites = entry(
    "pick-tab-favorites".into(),
    Icon::empty().path("icons/star-fill.svg").text_color(cx.theme().foreground),
    tr("commonFavorites").into(),
    Tab::Favorites,
  );
  let agents = options.agents.iter().map(|agent| {
    entry(
      SharedString::from(format!("pick-tab-{}", agent.id)),
      agent_icon(agent.icon.as_deref(), cx),
      agent.name.clone().into(),
      Tab::Agent(agent.id.clone()),
    )
  });
  let add = options.can_add.then(|| {
    let on_action = on_action.clone();
    Button::new("pick-add-agent")
      .ghost()
      .size_7()
      .cursor_pointer()
      .icon(Icon::new(IconName::Plus).text_color(cx.theme().muted_foreground))
      .tooltip(tr("modelCardSetUp"))
      .on_click(move |_, window, cx| on_action(CardAction::AddAgent, window, cx))
  });
  v_flex()
    .flex_none()
    .w_10()
    .py_1p5()
    .gap_1()
    .items_center()
    .border_r_1()
    .border_color(palette.border)
    .child(favorites)
    .child(div().w_6().h_px().bg(palette.border))
    .children(agents)
    .child(div().flex_1())
    .children(add)
}

/// The most models that get a ⌘ number: ⌘1 to ⌘9.
const SHORTCUT_MODELS: usize = 9;

/// One model of the list: the assistant it belongs to and its name; `None` is the assistant's default.
#[derive(Clone)]
struct Entry {
  agent: String,
  icon: Option<String>,
  name: Option<String>,
}

/// What a model is called; the default and an unknown name are shown as they are.
fn title_of(options: &Options, agent: &str, name: &str) -> String {
  let found = options.agents.iter().find(|one| one.id == agent).and_then(|one| one.models.iter().find(|model| model.name == name));
  found.and_then(|model| model.title.clone()).unwrap_or_else(|| name.to_string())
}

/// The models of the shown list that the search leaves.
fn entries(options: &Options, tab: &Tab, query: &str) -> Vec<Entry> {
  let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(query);
  // Further models show when asked for, when searched for, or when one of them is the chosen one.
  let listed = |choice: &Choice| !choice.more || options.view.more || !query.is_empty() || options.model.as_ref() == Some(&choice.name);
  let found = |choice: &Choice| matches(&choice.name) || choice.title.as_deref().is_some_and(matches);
  let of = |agent: &AgentModels, name: Option<String>| Entry { agent: agent.id.clone(), icon: agent.icon.clone(), name };
  match tab {
    Tab::Favorites => options
      .favorites
      .iter()
      .filter_map(|key| {
        let (agent, model) = key.split_once('/')?;
        let agent = options.agents.iter().find(|one| one.id == agent)?;
        let listed = agent.models.iter().any(|choice| choice.name.eq_ignore_ascii_case(model) && found(choice));
        listed.then(|| of(agent, Some(model.to_string())))
      })
      .collect(),
    Tab::Agent(id) => {
      let Some(agent) = options.agents.iter().find(|agent| &agent.id == id) else { return Vec::new() };
      // "Default" leaves the choice to the assistant.
      let default = matches("default").then(|| of(agent, None));
      let models = agent.models.iter().filter(|choice| found(choice) && listed(choice));
      default.into_iter().chain(models.map(|choice| of(agent, Some(choice.name.clone())))).collect()
    }
  }
}

/// One row of the list: the logo, the name with a check when chosen, the star and the ⌘ number.
fn model_row(options: &Options, entry: &Entry, number: Option<usize>, on_action: &OnAction, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let name = entry.name.clone().unwrap_or_else(|| tr("commonDefault").to_string());
  let id = SharedString::from(format!("pick-model-{}", favorite_key(&entry.agent, &name)));
  let label = title_of(options, &entry.agent, &name);
  let chosen = options.current == entry.agent && options.model == entry.name;
  // Only a named model can be starred: the default is not one model.
  let star = entry.name.as_ref().map(|name| {
    let key = favorite_key(&entry.agent, name);
    let starred = options.favorites.contains(&key);
    let on_action = on_action.clone();
    let button = Button::new(SharedString::from(format!("pick-star-{key}")))
      .ghost()
      .xsmall()
      .cursor_pointer()
      .icon(Icon::empty().path(if starred { "icons/star-fill.svg" } else { "icons/star.svg" }).text_color(if starred {
        cx.theme().warning
      } else {
        muted
      }))
      .tooltip(if starred { tr("commonRemoveFavorites") } else { tr("commonAddToFavorites") })
      // The star must not also choose the model of its row.
      .on_click(move |_, window, cx| {
        cx.stop_propagation();
        on_action(CardAction::Favorite(key.clone()), window, cx);
      });
    // An empty star shows only on the row under the pointer.
    div().flex_none().when(!starred, |star| star.opacity(0.).group_hover(id.clone(), |star| star.opacity(1.))).child(button)
  });
  let (agent, value, on_action) = (entry.agent.clone(), entry.name.clone(), on_action.clone());
  h_flex()
    .id(id.clone())
    .group(id)
    .h_7()
    .flex_none()
    .px_2()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    .hover(|row| row.bg(palette.hover))
    .child(agent_icon(entry.icon.as_deref(), cx).size_3p5().flex_none())
    .child(div().min_w_0().truncate().child(label))
    .children(chosen.then(|| Icon::new(IconName::Check).size_3p5().flex_none().text_color(muted)))
    .child(div().flex_1())
    .children(star)
    .children(number.map(|number| {
      div()
        .flex_none()
        .px_1p5()
        .rounded_md()
        .text_xs()
        .text_color(muted)
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .child(format!("⌘{number}"))
    }))
    .on_click(move |_, window, cx| on_action(CardAction::Model { agent: agent.clone(), name: value.clone() }, window, cx))
}

/// The reasoning levels the chosen model takes.
fn reasoning(options: &Options, on_action: &OnAction, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  let chosen = options.agents.iter().find(|agent| agent.id == options.current);
  let chosen = chosen.and_then(|agent| agent.models.iter().find(|choice| options.model.as_ref() == Some(&choice.name)));
  let taken = chosen.map(|choice| choice.levels.as_slice()).unwrap_or_default();
  let offered = options.efforts.iter().filter(|effort| taken.is_empty() || taken.contains(&effort.name));
  let levels = std::iter::once(None).chain(offered.map(|effort| Some(effort.name.clone()))).map(|name| {
    let checked = options.effort == name;
    let (on_action, value) = (on_action.clone(), name.clone());
    h_flex()
      .id(SharedString::from(format!("pick-effort-{}", name.as_deref().unwrap_or_default())))
      .h_8()
      .flex_none()
      .px_2()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(div().flex_1().min_w_0().truncate().child(name.map_or_else(|| tr("commonDefault").to_string(), |name| tr(&name).to_string())))
      .children(checked.then(|| Icon::new(IconName::Check).size_3p5()))
      .on_click(move |_, window, cx| on_action(CardAction::Effort(value.clone()), window, cx))
  });
  float_box(cx).w_48().id("pick-effort-list").max_h(rems(20.)).overflow_y_scroll().children(levels)
}

/// One row of the model button's menu: what it sets, what is set, and an arrow to the choices.
fn section_row(options: &Options, section: Section, on_action: &OnAction, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let (id, title, value) = match section {
    Section::Effort => {
      let effort = options.effort.as_deref().map_or_else(|| tr("commonDefault").to_string(), |effort| tr(effort).to_string());
      ("pick-section-effort", tr("agentSettingsEffort"), h_flex().child(effort))
    }
    Section::Model => {
      let icon = options.agents.iter().find(|agent| agent.id == options.current).and_then(|agent| agent.icon.clone());
      let value = h_flex().gap_1p5().items_center().child(agent_icon(icon.as_deref(), cx).size_3p5()).child(model_name_of(options));
      ("pick-section-model", tr("commonModel"), value)
    }
  };
  let (on_action, search) = (on_action.clone(), options.search.clone());
  h_flex()
    .id(id)
    .h_8()
    .px_2()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    .hover(|row| row.bg(palette.hover))
    .when(options.view.section == Some(section), |row| row.bg(palette.hover))
    .child(div().flex_1().child(title))
    .child(value.text_color(muted))
    .child(Icon::new(IconName::ChevronRight).size_3p5().text_color(muted))
    .test_support()
    .on_click(move |_, window, cx| {
      on_action(CardAction::Open(section), window, cx);
      // The models open with the keyboard in their search, so that typing narrows them at once.
      if section == Section::Model {
        let field = search.clone();
        window.defer(cx, move |window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
      }
    })
    .into_any_element()
}

/// The menu of the model button and, beside it, what was opened from it. ⌘ and a number choose the model with that number.
pub(crate) fn options_card(options: &Options, on_action: OnAction, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let query = options.search.read(cx).value().trim().to_lowercase();
  let tab = options.view.tab.clone().unwrap_or_else(|| Tab::Agent(options.current.clone()));
  let shown = entries(options, &tab, &query);
  // The default is not numbered, so that ⌘1 is the first model.
  let numbered: Vec<Entry> = shown.iter().filter(|entry| entry.name.is_some()).take(SHORTCUT_MODELS).cloned().collect();
  let mut number = 0;
  let mut rows: Vec<AnyElement> = Vec::new();
  for entry in &shown {
    let mark = entry.name.is_some().then(|| {
      number += 1;
      number
    });
    rows.push(model_row(options, entry, mark.filter(|number| *number <= SHORTCUT_MODELS), &on_action, cx).into_any_element());
  }
  // The further models wait behind one row.
  let hidden = match &tab {
    Tab::Agent(id) if query.is_empty() && !options.view.more => {
      let agent = options.agents.iter().find(|agent| &agent.id == id);
      agent.is_some_and(|agent| agent.models.iter().any(|model| model.more && options.model.as_ref() != Some(&model.name)))
    }
    _ => false,
  };
  if hidden {
    let on_action = on_action.clone();
    let button = Button::new("pick-show-more")
      .ghost()
      .small()
      .cursor_pointer()
      .label(tr("modelCardShowMore"))
      .text_color(muted)
      .on_click(move |_, window, cx| on_action(CardAction::ShowMore, window, cx));
    rows.push(h_flex().flex_none().child(button).into_any_element());
  }
  if rows.is_empty() {
    let empty = if tab == Tab::Favorites && query.is_empty() { tr("modelCardStarModelKeep") } else { tr("modelCardNoMatching") };
    rows.push(div().h_7().px_2().flex().items_center().text_color(muted).child(empty).into_any_element());
  }
  let section = options.view.section.map(|section| match section {
    Section::Effort => reasoning(options, &on_action, cx).into_any_element(),
    Section::Model => {
      // The field is a line under its text, not a box.
      let search = div()
        .flex_none()
        .mx_1()
        .mb_1()
        .border_b_1()
        .border_color(palette.border)
        .child(Input::new(&options.search).small().appearance(false).prefix(Icon::new(IconName::Search).size_4().text_color(muted)));
      let models = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_1p5()
        .child(search)
        .child(v_flex().id("pick-model-list").flex_1().min_h_0().gap_0p5().overflow_y_scroll().children(rows));
      let rail = rail(options, &tab, &on_action, cx);
      float_box(cx).p_0().w(rems(22.)).child(h_flex().h(rems(24.)).items_start().child(rail.h_full()).child(models)).into_any_element()
    }
  });
  let efforts = (!options.efforts.is_empty()).then(|| section_row(options, Section::Effort, &on_action, cx));
  let menu = float_box(cx).w_56().children(efforts).child(section_row(options, Section::Model, &on_action, cx));
  h_flex()
    .gap_1()
    .items_end()
    .text_size(FONT_SIZE_SM)
    .on_key_down(move |event, window, cx| {
      if !event.keystroke.modifiers.platform {
        return;
      }
      let Some(number) = event.keystroke.key.parse::<usize>().ok().filter(|number| (1..=SHORTCUT_MODELS).contains(number)) else { return };
      if let Some(entry) = numbered.get(number - 1) {
        on_action(CardAction::Model { agent: entry.agent.clone(), name: entry.name.clone() }, window, cx);
        cx.stop_propagation();
      }
    })
    .child(menu)
    .children(section)
}

/// The chosen model as it is called; with none named, the one reported, else the assistant's name.
fn model_name_of(options: &Options) -> String {
  let model = options.model.as_ref().filter(|name| !name.is_empty()).map(|name| title_of(options, &options.current, name));
  let model = model.or_else(|| (!options.reported.is_empty()).then(|| options.reported.clone()));
  let agent = options.agents.iter().find(|agent| agent.id == options.current).map(|agent| agent.name.clone());
  model.or(agent).unwrap_or_else(|| tr("commonDefaultModel").to_string())
}

/// The label of the model button: the model, then how hard it thinks in a lighter color. With no model named, the assistant's name.
fn model_label(options: &Options, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  h_flex()
    .gap_1()
    .items_center()
    .child(div().child(model_name_of(options)))
    .children(options.effort.as_deref().map(|effort| div().text_color(muted).child(tr(effort).to_string())))
}

/// The button with the model and its reasoning, opening the card.
pub(crate) fn options_button(
  id: &'static str,
  options: Options,
  open: bool,
  on_open: impl Fn(bool, &mut Window, &mut App) + 'static,
  content: impl Fn(&mut Window, &mut App) -> Div + 'static,
  cx: &App,
) -> AnyElement {
  let search = options.search.clone();
  let icon = options.agents.iter().find(|agent| agent.id == options.current).and_then(|agent| agent.icon.clone());
  let chevron = Icon::new(IconName::ChevronDown).size_3().text_color(cx.theme().muted_foreground);
  let label = h_flex().gap_1p5().items_center().child(agent_icon(icon.as_deref(), cx).size_4()).child(model_label(&options, cx)).child(chevron);
  let trigger = chip(Button::new(id), cx).child(label);
  Popover::new(SharedString::from(format!("{id}-popover")))
    .anchor(Anchor::BottomLeft)
    .appearance(false)
    .open(open)
    .on_open_change(move |open, window, cx| {
      // Opening starts from an empty search.
      if *open {
        search.update(cx, |input, cx| input.set_value("", window, cx));
      }
      on_open(*open, window, cx)
    })
    .trigger(trigger)
    .content(move |_, window, cx| content(window, cx))
    .into_any_element()
}
