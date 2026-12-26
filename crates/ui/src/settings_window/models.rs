//! The Models page: the model and effort each assistant starts with, a model typed by hand, and the one commit messages use.

use super::look::letter_tile;
use super::{card, row, section};
use crate::menu::MenuButton as _;
use crate::settings::{SettingsModel, Store};
use crate::strings::tr;
use crate::theme::colors;
use crate::workspace::Workspace;
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Choice},
};
use gpui_kit::{
  component::{
    button::Button,
    h_flex,
    input::{InputEvent, InputState},
    menu::PopupMenuItem,
    v_flex, Sizable as _,
  },
  *,
};
use ws_storage::AgentProvider;

/// The content of the Models page.
pub(super) struct ModelsPage {
  store: Store,
  workspace: Entity<Workspace>,
  /// The box of each assistant's model name, by the assistant's id.
  typed: Vec<(String, Entity<InputState>)>,
  _subscriptions: Vec<Subscription>,
}

impl ModelsPage {
  /// Makes a box for every assistant that is on and takes a model.
  pub(super) fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let store = Store(model.clone());
    let agents = store.preferences(cx).agents;
    let mut typed = Vec::new();
    let mut subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
    for assistant in enabled(&agents).into_iter().filter(|assistant| !assistant.models.is_empty()) {
      let value = agents.provider(&assistant.id).model;
      let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("modelsNamePlaceholder")).default_value(value));
      let id = assistant.id.clone();
      subscriptions.push(cx.subscribe(&input, move |this: &mut Self, input, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          let (value, id) = (input.read(cx).value().trim().to_string(), id.clone());
          update_agents(&this.store, cx, |agents| agents.providers.entry(id).or_default().model = value);
        }
      }));
      typed.push((assistant.id, input));
    }
    Self { store, workspace, typed, _subscriptions: subscriptions }
  }

  /// A menu that keeps one of the choices in a text of the assistant; the empty name leaves it to the assistant.
  fn pick(&self, id: SharedString, agent: &str, choices: &[Choice], field: fn(&mut AgentProvider) -> &mut String, cx: &App) -> impl IntoElement {
    let mut agents = self.store.preferences(cx).agents;
    let current = field(agents.providers.entry(agent.to_string()).or_default()).clone();
    let listed: Vec<(String, String)> = std::iter::once((String::new(), tr("agentAgentDefault").to_string()))
      .chain(choices.iter().map(|choice| (choice.name.clone(), choice.title.clone().unwrap_or_else(|| choice.name.clone()))))
      .collect();
    // A name typed by hand is shown as it is.
    let label = listed.iter().find(|(name, _)| name.eq_ignore_ascii_case(&current)).map_or_else(|| current.clone(), |(_, title)| title.clone());
    let (store, agent) = (self.store.clone(), agent.to_string());
    Button::new(id).small().outline().label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
      for (name, title) in &listed {
        let (store, agent, value) = (store.clone(), agent.clone(), name.clone());
        menu = menu.item(PopupMenuItem::new(title.clone()).checked(*name == current).on_click(move |_, _, cx| {
          let (agent, value) = (agent.clone(), value.clone());
          update_agents(&store, cx, |agents| *field(agents.providers.entry(agent).or_default()) = value);
        }));
      }
      menu
    })
  }
}

impl Render for ModelsPage {
  /// A card for every assistant, then the writing of commit messages.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let agents = self.store.preferences(cx).agents;
    let mut page = v_flex().w_full().gap_8();
    for assistant in enabled(&agents) {
      let Some((_, input)) = self.typed.iter().find(|(id, _)| *id == assistant.id) else { continue };
      // A choice from the menu replaces what the box shows.
      let chosen = agents.provider(&assistant.id).model;
      if input.read(cx).value().trim() != chosen {
        input.update(cx, |input, cx| input.set_value(chosen, window, cx));
      }
      let model = self.pick(format!("model-{}", assistant.id).into(), &assistant.id, &assistant.models, |provider| &mut provider.model, cx);
      let mut rows = vec![
        row("icons/cpu.svg", tr("commonModel"), tr("agentNewConversations"), model, cx),
        row("icons/pencil.svg", tr("modelsOtherName"), tr("modelsOtherNameHint"), div().w_64().child(crate::components::soft_input(input, cx)), cx),
      ];
      if !assistant.efforts.is_empty() {
        let effort = self.pick(format!("effort-{}", assistant.id).into(), &assistant.id, &assistant.efforts, |provider| &mut provider.effort, cx);
        rows.push(row("icons/gauge.svg", tr("agentSettingsEffort"), tr("agentHowHardModel"), effort, cx));
      }
      page = page.child(
        v_flex()
          .gap_2()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(letter_tile(&assistant.name, cx).size_6().rounded_md())
              .child(div().font_weight(FontWeight::SEMIBOLD).child(assistant.name.clone())),
          )
          .child(card(&palette, rows)),
      );
    }
    // An agent brings its own model, so the button names the agent then.
    let settings = self.store.0.read(cx);
    let commit = crate::workspace::commit_agent::agent_name(&settings.commitgen, &settings.preferences.agents)
      .unwrap_or_else(|| settings.commitgen.model.clone());
    let workspace = self.workspace.clone();
    let change = Button::new("commit-model")
      .small()
      .outline()
      .label(commit)
      .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.open_commit_settings(window, cx)));
    page.child(section(
      tr("modelsGitText"),
      card(&palette, vec![row("icons/git-commit-horizontal.svg", tr("modelsCommitModel"), tr("modelsCommitModelHint"), change, cx)]),
    ))
  }
}
