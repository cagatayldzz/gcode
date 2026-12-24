//! The card behind the model button of a message box: the favorite models and the assistants in a rail at the left, a searchable list
//! of models in the middle, how hard the model may think at the right, and below them how much the assistant may do without asking.

use crate::strings::tr;
use crate::{
  assistants::Choice,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    label::Label,
    popover::Popover,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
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

/// What is open inside the card. The owner of the button keeps it, so that it survives drawing the card again.
#[derive(Clone, Default)]
pub(crate) struct CardView {
  /// The list the user went to; `None` is the list of the chosen assistant.
  pub tab: Option<Tab>,
  /// The permissions are open above the button at the bottom.
  pub permissions_open: bool,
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
  /// Nothing can be changed while the assistant is at work.
  pub locked: bool,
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
  Permissions(bool),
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
    return (tr("commonDefault").into(), tr("modelCardBehaveAsYouSetTheAssistant").into());
  };
  (tr(choice.title.as_ref().unwrap_or(&choice.name)).to_string().into(), tr(choice.description.as_deref().unwrap_or_default()).to_string().into())
}

/// The permissions: one icon per mode side by side, then the name and meaning of the chosen one.
pub(crate) fn permissions_panel(options: &Options, on_action: OnAction, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let names: Vec<Option<String>> = std::iter::once(None).chain(options.modes.iter().map(|mode| Some(mode.name.clone()))).collect();
  let segments = names.into_iter().map(|name| {
    let chosen = options.mode == name;
    let (title, _) = mode_text(&options.modes, name.as_deref());
    let (on_action, value) = (on_action.clone(), name.clone());
    Button::new(SharedString::from(format!("pick-mode-{}", name.as_deref().unwrap_or_default())))
      .ghost()
      .small()
      .flex_1()
      .cursor_pointer()
      .disabled(options.locked)
      .when(chosen, |button| button.bg(palette.selected))
      .icon(Icon::empty().path(mode_icon(name.as_deref())).text_color(if chosen { cx.theme().foreground } else { muted }))
      .tooltip(title)
      .on_click(move |_, window, cx| on_action(CardAction::Mode(value.clone()), window, cx))
  });
  let (title, meaning) = mode_text(&options.modes, options.mode.as_deref());
  let warning = crate::assistants::unrestricted(&options.modes, options.mode.as_deref()).then(|| cx.theme().warning);
  v_flex()
    .w_72()
    .p_2()
    .gap_2()
    .text_size(FONT_SIZE_SM)
    .child(div().text_xs().text_color(muted).child(tr("modelCardPermissions")))
    .child(h_flex().p_0p5().gap_0p5().rounded_md().bg(crate::theme::raised(palette.surface_alt, cx)).children(segments))
    .child(
      v_flex()
        .gap_1()
        .child(Label::new(title).when_some(warning, |label, color| label.text_color(color)))
        .child(div().text_xs().text_color(warning.unwrap_or(muted)).child(meaning)),
    )
}

/// The button that names the current permissions, with their icon.
pub(crate) fn permissions_trigger(id: &'static str, options: &Options, cx: &App) -> Button {
  // A mode that acts without asking stands out from the quiet ones.
  let unrestricted = crate::assistants::unrestricted(&options.modes, options.mode.as_deref());
  let color = if unrestricted { cx.theme().warning } else { cx.theme().muted_foreground };
  let (title, _) = mode_text(&options.modes, options.mode.as_deref());
  Button::new(id)
    .ghost()
    .small()
    .cursor_pointer()
    .icon(Icon::empty().path(mode_icon(options.mode.as_deref())).text_color(color))
    .label(title)
    .text_color(color)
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
      .tooltip(tr("modelCardSetUpAssistants"))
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
      .tooltip(if starred { tr("commonRemoveFromFavorites") } else { tr("commonAddToFavorites") })
      // The star must not also choose the model of its row.
      .on_click(move |_, window, cx| {
        cx.stop_propagation();
        on_action(CardAction::Favorite(key.clone()), window, cx);
      });
    // An empty star shows only on the row under the pointer.
    div().flex_none().when(!starred, |star| star.opacity(0.).group_hover(id.clone(), |star| star.opacity(1.))).child(button)
  });
  let (agent, value, on_action) = (entry.agent.clone(), entry.name.clone(), on_action.clone());
  let locked = options.locked;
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
    .on_click(move |_, window, cx| {
      if !locked {
        on_action(CardAction::Model { agent: agent.clone(), name: value.clone() }, window, cx)
      }
    })
}

/// The column of reasoning levels, under a heading with the model they apply to.
fn reasoning(options: &Options, on_action: &OnAction, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let model = options.model.as_ref().map_or_else(|| options.reported.clone(), |name| title_of(options, &options.current, name));
  // Only the levels the chosen model takes.
  let chosen = options.agents.iter().find(|agent| agent.id == options.current);
  let chosen = chosen.and_then(|agent| agent.models.iter().find(|choice| options.model.as_ref() == Some(&choice.name)));
  let taken = chosen.map(|choice| choice.levels.as_slice()).unwrap_or_default();
  let offered = options.efforts.iter().filter(|effort| taken.is_empty() || taken.contains(&effort.name));
  let levels = std::iter::once(None).chain(offered.map(|effort| Some(effort.name.clone()))).map(|name| {
    let checked = options.effort == name;
    let (on_action, value) = (on_action.clone(), name.clone());
    h_flex()
      .id(SharedString::from(format!("pick-effort-{}", name.as_deref().unwrap_or_default())))
      .h_7()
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
  v_flex()
    .id("pick-effort-list")
    .w_40()
    .h_full()
    .flex_none()
    .p_1p5()
    .overflow_y_scroll()
    .border_l_1()
    .border_color(palette.border)
    .child(
      h_flex()
        .h_7()
        .flex_none()
        .mx_2()
        .mb_1()
        .gap_2()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(palette.border)
        .text_color(muted)
        .child(tr("modelCardReasoning"))
        .child(div().min_w_0().truncate().text_xs().child(model)),
    )
    .children(levels)
}

/// The whole card. ⌘ and a number choose the model with that number.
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
    let empty = if tab == Tab::Favorites && query.is_empty() { tr("modelCardStarAModelToKeepIt") } else { tr("modelCardNoMatchingModels") };
    rows.push(div().h_7().px_2().flex().items_center().text_color(muted).child(empty).into_any_element());
  }
  // The field is a line under its text, not a box.
  let search = div()
    .flex_none()
    .mx_1()
    .mb_1()
    .border_b_1()
    .border_color(cx.theme().primary)
    .child(Input::new(&options.search).small().appearance(false).prefix(Icon::new(IconName::Search).size_4().text_color(muted)));
  let models = v_flex()
    .flex_1()
    .min_w_0()
    .h_full()
    .p_1p5()
    .child(search)
    .child(v_flex().id("pick-model-list").flex_1().min_h_0().gap_0p5().overflow_y_scroll().children(rows));
  let efforts = (!options.efforts.is_empty()).then(|| reasoning(options, &on_action, cx));
  // The permissions are one button at the bottom right; they open above it, inside the card, so that choosing does not close it.
  let permissions = (!options.modes.is_empty()).then(|| {
    let open = options.view.permissions_open;
    let toggle = on_action.clone();
    let panel = open.then(|| {
      div()
        .absolute()
        .right_2()
        .bottom_10()
        .rounded_md()
        .border_1()
        .border_color(palette.border)
        .bg(cx.theme().popover)
        .shadow_lg()
        .occlude()
        .child(permissions_panel(options, on_action.clone(), cx))
    });
    let button = permissions_trigger("pick-mode-button", options, cx)
      .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronUp }).size_3p5().text_color(muted))
      .on_click(move |_, window, cx| toggle(CardAction::Permissions(!open), window, cx));
    (h_flex().flex_none().px_1p5().py_1().border_t_1().border_color(palette.border).justify_end().child(button), panel)
  });
  let (footer, panel) = permissions.map_or((None, None), |(footer, panel)| (Some(footer), panel));
  let numbers = on_action.clone();
  let locked = options.locked;
  let rail = rail(options, &tab, &on_action, cx);
  v_flex()
    .relative()
    .w(rems(30.))
    .text_size(FONT_SIZE_SM)
    .on_key_down(move |event, window, cx| {
      if locked || !event.keystroke.modifiers.platform {
        return;
      }
      let Some(number) = event.keystroke.key.parse::<usize>().ok().filter(|number| (1..=SHORTCUT_MODELS).contains(number)) else { return };
      if let Some(entry) = numbered.get(number - 1) {
        numbers(CardAction::Model { agent: entry.agent.clone(), name: entry.name.clone() }, window, cx);
        cx.stop_propagation();
      }
    })
    .child(h_flex().h(rems(17.)).items_start().child(rail.h_full()).child(models).children(efforts))
    .children(footer)
    .children(panel)
}

/// The label of the model button: the model, then how hard it thinks in a lighter color. With no model named, the assistant's name.
fn model_label(options: &Options, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  let model = options.model.as_ref().filter(|name| !name.is_empty()).map(|name| title_of(options, &options.current, name));
  let model = model.or_else(|| (!options.reported.is_empty()).then(|| options.reported.clone()));
  let agent = options.agents.iter().find(|agent| agent.id == options.current).map(|agent| agent.name.clone());
  h_flex()
    .gap_1()
    .items_center()
    .child(Label::new(model.or(agent).unwrap_or_else(|| tr("commonDefaultModel").to_string())))
    .children(options.effort.as_deref().map(|effort| Label::new(tr(effort).to_string()).text_color(muted)))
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
  let trigger = Button::new(id)
    .cursor_pointer()
    .ghost()
    .small()
    .h_7()
    .rounded_md()
    .disabled(options.locked)
    .child(h_flex().gap_1p5().items_center().child(agent_icon(icon.as_deref(), cx).size_4()).child(model_label(&options, cx)));
  Popover::new(SharedString::from(format!("{id}-popover")))
    .anchor(Anchor::BottomRight)
    .p_0()
    .rounded_md()
    .open(open)
    .on_open_change(move |open, window, cx| {
      // Opening starts from an empty search with the keyboard in it, so that typing narrows the models at once.
      if *open {
        search.update(cx, |input, cx| input.set_value("", window, cx));
        let field = search.clone();
        window.defer(cx, move |window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
      }
      on_open(*open, window, cx)
    })
    .trigger(trigger)
    .content(move |_, window, cx| content(window, cx))
    .into_any_element()
}
