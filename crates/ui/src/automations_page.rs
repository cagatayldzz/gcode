//! Settings, Automations: prompts that an agent is given on a schedule while the app is open.

use crate::menu::MenuButton as _;
use crate::{
  agent_settings::update_agents,
  assistants::enabled,
  components::soft_input,
  settings::{SettingsModel, Store},
  settings_window::{card, row},
  theme::{colors, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputState, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    v_flex, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  path::PathBuf,
  time::{SystemTime, UNIX_EPOCH},
};
use ws_storage::{Automation, Every};

/// The automation being written.
struct Draft {
  name: Entity<InputState>,
  prompt: Entity<TextareaState>,
  project: PathBuf,
  agent: String,
  every: Every,
}

/// The content of the page.
pub(crate) struct AutomationsPage {
  store: Store,
  workspace: Entity<Workspace>,
  draft: Option<Draft>,
}

impl AutomationsPage {
  /// Makes the page with nothing being written.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>) -> Self {
    Self { store: Store(model), workspace, draft: None }
  }

  /// Opens the form for a new automation. Only agents that talk as a chat can run without anybody at a terminal.
  fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let project = self.workspace.read(cx).automation_projects().into_iter().next();
    let agent = enabled(&self.store.preferences(cx).agents).into_iter().find(|assistant| !assistant.chat.is_empty());
    let (Some((project, _)), Some(agent)) = (project, agent) else {
      window.push_notification(crate::failure("Add a project and turn on an agent that can chat first."), cx);
      return;
    };
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
    let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("What should the agent do each time?"));
    self.draft = Some(Draft { name, prompt, project, agent: agent.id, every: Every::default() });
    cx.notify();
  }

  /// Keeps the written automation; its first run is one period from now.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(draft) = &self.draft else { return };
    let name = draft.name.read(cx).value().trim().to_string();
    let prompt = draft.prompt.read(cx).value().trim().to_string();
    if name.is_empty() || prompt.is_empty() {
      window.push_notification(crate::failure("Give the automation a name and a prompt."), cx);
      return;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let automation = Automation {
      id: now.as_nanos().to_string(),
      name,
      project: draft.project.clone(),
      agent: draft.agent.clone(),
      prompt,
      every: draft.every,
      enabled: true,
      last_run: now.as_secs(),
    };
    update_agents(&self.store, cx, |agents| agents.automations.push(automation));
    self.draft = None;
    cx.notify();
  }

  /// The form of a new automation.
  fn form(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let page = cx.entity();
    let projects = self.workspace.read(cx).automation_projects();
    let project_name = projects.iter().find(|(path, _)| *path == draft.project).map(|(_, name)| name.clone()).unwrap_or_default();
    let project = {
      let (page, current) = (page.clone(), draft.project.clone());
      Button::new("automation-project").small().outline().label(project_name).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
        for (path, name) in &projects {
          let (page, path) = (page.clone(), path.clone());
          menu = menu.item(PopupMenuItem::new(name.clone()).checked(current == path).on_click(move |_, _, cx| {
            page.update(cx, |this, cx| {
              if let Some(draft) = &mut this.draft {
                draft.project = path.clone();
              }
              cx.notify();
            })
          }));
        }
        menu
      })
    };
    let chats: Vec<(String, String)> = enabled(&self.store.preferences(cx).agents)
      .into_iter()
      .filter(|assistant| !assistant.chat.is_empty())
      .map(|assistant| (assistant.id, assistant.name))
      .collect();
    let agent_name = chats.iter().find(|(id, _)| *id == draft.agent).map(|(_, name)| name.clone()).unwrap_or_default();
    let agent = {
      let (page, current) = (page.clone(), draft.agent.clone());
      Button::new("automation-agent").small().outline().label(agent_name).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
        for (id, name) in &chats {
          let (page, id) = (page.clone(), id.clone());
          menu = menu.item(PopupMenuItem::new(name.clone()).checked(current == id).on_click(move |_, _, cx| {
            page.update(cx, |this, cx| {
              if let Some(draft) = &mut this.draft {
                draft.agent = id.clone();
              }
              cx.notify();
            })
          }));
        }
        menu
      })
    };
    let every = {
      let current = draft.every;
      Button::new("automation-every").small().outline().label(current.label()).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
        for every in Every::ALL {
          let page = page.clone();
          menu = menu.item(PopupMenuItem::new(every.label()).checked(current == every).on_click(move |_, _, cx| {
            page.update(cx, |this, cx| {
              if let Some(draft) = &mut this.draft {
                draft.every = every;
              }
              cx.notify();
            })
          }));
        }
        menu
      })
    };
    let text = v_flex().gap_2().px_4().py_3().child(soft_input(&draft.name, cx)).child(Textarea::new(&draft.prompt).h(rems(6.)));
    let actions = h_flex()
      .gap_2()
      .justify_end()
      .px_4()
      .py_3()
      .child(Button::new("automation-cancel").small().ghost().label("Cancel").on_click(cx.listener(|this, _, _, cx| {
        this.draft = None;
        cx.notify();
      })))
      .child(Button::new("automation-save").small().primary().label("Create").on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
    card(
      &palette,
      vec![
        text,
        row("Project", "Where it works.", project, &palette),
        row("Agent", "Who is asked.", agent, &palette),
        row("Schedule", "A time missed while the app was closed runs once when it opens.", every, &palette),
        actions,
      ],
    )
  }
}

// Draw the automations and, while one is written, its form.
impl Render for AutomationsPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let automations = self.store.preferences(cx).agents.automations;
    let projects = self.workspace.read(cx).automation_projects();
    let rows: Vec<Div> = automations
      .into_iter()
      .map(|automation| {
        let project = projects.iter().find(|(path, _)| *path == automation.project).map_or("Project not listed", |(_, name)| name.as_str());
        let detail = format!("{project} · {}", automation.every.label());
        let (switch_store, remove_store) = (self.store.clone(), self.store.clone());
        let (id, switched, removed) = (automation.id.clone(), automation.id.clone(), automation.id.clone());
        let workspace = self.workspace.clone();
        h_flex()
          .gap_3()
          .px_4()
          .py_3()
          .items_center()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(automation.name.clone()).font_weight(FontWeight::MEDIUM))
              .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
          )
          .child(Button::new(SharedString::from(format!("automation-run-{id}"))).small().outline().label("Run now").on_click(move |_, window, cx| {
            let automation = automation.clone();
            workspace.update(cx, |workspace, cx| workspace.run_automation(automation, window, cx))
          }))
          .child(
            Switch::new(SharedString::from(format!("automation-on-{id}")))
              .checked(self.store.0.read(cx).preferences.agents.automations.iter().any(|other| other.id == id && other.enabled))
              .on_click(move |value, _, cx| {
                let (value, id) = (*value, switched.clone());
                update_agents(&switch_store, cx, |agents| {
                  agents.automations.iter_mut().filter(|other| other.id == id).for_each(|other| other.enabled = value)
                });
              }),
          )
          .child(
            Button::new(SharedString::from(format!("automation-remove-{removed}")))
              .ghost()
              .small()
              .icon(IconName::Delete)
              .tooltip("Delete")
              .on_click(move |_, _, cx| {
                let id = removed.clone();
                update_agents(&remove_store, cx, |agents| agents.automations.retain(|other| other.id != id));
              }),
          )
      })
      .collect();
    let add = h_flex().justify_end().child(
      Button::new("automation-new").small().outline().label("New automation…").on_click(cx.listener(|this, _, window, cx| this.begin(window, cx))),
    );
    let mut content = v_flex().gap_3();
    match &self.draft {
      Some(draft) => content = content.child(self.form(draft, cx)),
      None => content = content.child(add),
    }
    if !rows.is_empty() {
      content = content.child(card(&palette, rows));
    }
    content.child(
      Label::new("Automations run while the app is open, in trusted projects. Each run is a new conversation you can open from the project.")
        .text_size(FONT_SIZE_SM)
        .text_color(palette.text_secondary),
    )
  }
}
