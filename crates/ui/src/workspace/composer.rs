//! The window a new conversation starts in: what to build, with which assistant and in which project. Sending starts the
//! conversation in the project's folder, or runs the assistant in a terminal there.

use super::*;
use crate::components::{action_rows, layout_switch, server_rows, side_card, CardAct};
use crate::menu::MenuButton as _;
use crate::message_box::{attach_button, message_card_with};
use crate::model_card::{
  options_button, options_card, permissions_panel, permissions_trigger, toggle_favorite, AgentModels, CardAction, CardView, OnAction, Options,
};
use crate::{
  account_names::{masked, masked_label, read_name, sign_in_file, told_apart},
  agent_accounts::Key as AccountKey,
  agent_settings::update_agents,
  assistants::{command_line, default_mode, enabled, named, quoted, Assistant, Choice},
  project_setup::SetupMode,
};
use gpui_kit::component::{
  menu::PopupMenuItem,
  popover::Popover,
  resizable::{h_resizable, resizable_panel},
};
use std::rc::Rc;
use ws_conversation::Conversation;
use ws_storage::{AgentAccount, AgentPreferences};

/// The choices of the conversation being written.
pub(super) struct Composer {
  pub project: PathBuf,
  /// The draft the message is kept in; `None` until something is written.
  pub draft: Option<String>,
  /// The id of the chosen assistant.
  pub assistant: String,
  /// The chosen model and mode of the assistant; `None` leaves them to it.
  pub model: Option<usize>,
  pub mode: Option<usize>,
  /// How hard the model may think; `None` is the user's setting for the assistant.
  pub effort: Option<usize>,
  /// The card of the model, its reasoning and its permissions is open, and what is open inside it.
  pub options_open: bool,
  pub card: CardView,
  /// The permissions under the box are open.
  pub permissions_open: bool,
  /// The sign-in picked for this conversation, by the id of an added account (`Some(None)` is the agent's own); `None` follows
  /// the one marked in Settings.
  pub account: Option<Option<String>>,
  /// The terminal drawer under the box and the panel at the right, as a conversation has them; they go along into it.
  pub terminal_open: bool,
  pub side_open: bool,
  /// The card with the project's actions, branch and servers, at the right of the box.
  pub card_open: bool,
}

impl Workspace {
  /// The assistants the project has not switched off.
  fn enabled_assistants(&self, project: &Path, cx: &App) -> Vec<Assistant> {
    let off = self.projects.projects.iter().find(|entry| entry.path == project).map(|entry| entry.disabled_assistants.clone()).unwrap_or_default();
    let allowed: Vec<Assistant> =
      enabled(&self.settings.read(cx).preferences.agents).into_iter().filter(|assistant| !off.contains(&assistant.id)).collect();
    // Programs that are not installed are not offered, unless that would leave nothing to choose.
    let missing = crate::model_catalog::current().missing;
    match allowed.iter().all(|assistant| missing.contains(&assistant.id)) {
      true => allowed,
      false => allowed.into_iter().filter(|assistant| !missing.contains(&assistant.id)).collect(),
    }
  }

  /// Opens the window for a new conversation in `project`. While one is being written this only moves it to that project; otherwise the
  /// window starts empty, since what was written before is a draft of its own.
  pub(super) fn open_composer(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.composer.is_none() {
      self.empty_composer(window, cx);
    }
    let draft = self.composer.as_ref().and_then(|composer| composer.draft.clone());
    let previous = self.composer.as_ref().map(|composer| composer.assistant.clone());
    // Another project is chosen without closing what is open around the box; the drawer's shells belong to the project, so it closes.
    let side_open = self.composer.as_ref().is_some_and(|composer| composer.side_open);
    let card_open = self.composer.as_ref().is_none_or(|composer| composer.card_open);
    let agents = self.settings.read(cx).preferences.agents.clone();
    crate::model_discovery::refresh(&agents, cx);
    self.read_account_names(cx);
    let offered = self.enabled_assistants(&project, cx);
    let found = |id: &String| offered.iter().find(|assistant| &assistant.id == id);
    let assistant = previous.as_ref().and_then(found).or_else(|| found(&agents.default_agent)).or_else(|| offered.first()).cloned();
    let (model, mode) = assistant
      .as_ref()
      .map_or((None, None), |assistant| (named(&assistant.models, &agents.provider(&assistant.id).model), default_mode(assistant, &agents)));
    let assistant = assistant.map(|assistant| assistant.id).unwrap_or_default();
    self.leave_settings();
    self.composer = Some(Composer {
      project,
      draft,
      assistant,
      model,
      mode,
      effort: None,
      options_open: false,
      card: CardView::default(),
      permissions_open: false,
      account: None,
      terminal_open: false,
      side_open,
      card_open,
    });
    // The draft follows to the chosen project.
    self.keep_draft(cx);
    let input = self.composer_input.clone();
    window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    cx.notify();
  }

  /// Starts the conversation that was written.
  pub(super) fn start_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = self.composer.as_ref() else { return };
    // The assistant must not start reading files while a switch is replacing them.
    if let Some(branch) = &self.switching_branch {
      window.push_notification(crate::failure(format!("Still switching to {branch}. Send the message again in a moment.")), cx);
      return;
    }
    let (project, chosen) = (composer.project.clone(), composer.assistant.clone());
    let Some(assistant) = self.enabled_assistants(&project, cx).into_iter().find(|assistant| assistant.id == chosen) else {
      window.push_notification(crate::failure("Every assistant is switched off for this project. Turn one on in Project settings."), cx);
      return;
    };
    let agents = self.settings.read(cx).preferences.agents.clone();
    // The choice made in the box wins over the one in the settings.
    let effort =
      composer.effort.or_else(|| named(&assistant.efforts, &agents.provider(&assistant.id).effort)).and_then(|at| assistant.efforts.get(at));
    let account = composer_account(composer, &agents, &assistant.id).cloned();
    let options: Vec<Choice> = [composer.model.and_then(|at| assistant.models.get(at)), composer.mode.and_then(|at| assistant.modes.get(at)), effort]
      .into_iter()
      .flatten()
      .cloned()
      .collect();
    // Nothing is started in a project the user has not agreed to. What was written stays in the box until then.
    let mode = composer.mode.and_then(|at| assistant.modes.get(at));
    let unrestricted = mode.is_some_and(|mode| mode.unrestricted);
    if let Some(permission) = crate::trust_gate::needed(&self.settings.read(cx).trust, &project, &project, unrestricted) {
      self.ask_permission(permission, |this, window, cx| this.start_conversation(window, cx), window, cx);
      return;
    }
    // The pictures go as mentions of their files, after the text, as in a conversation.
    let mut message = self.composer_input.read(cx).value().trim_end().to_string();
    for image in &self.composer_images {
      if !message.is_empty() {
        message.push(' ');
      }
      message.push_str(&crate::chat::mention_of(image, &project));
    }
    // A terminal gets the chosen account as a variable in front of the program.
    let prefix = account
      .as_ref()
      .zip(assistant.account.as_ref())
      .map(|(account, commands)| format!("{}={} ", commands.variable, quoted(&account.folder().to_string_lossy())));
    let line = || {
      let mut command = assistant.clone();
      command.program = format!("{}{}", prefix.as_deref().unwrap_or_default(), assistant.program);
      command_line(&command, &options.iter().collect::<Vec<_>>(), &message, "")
    };
    // An assistant that talks in JSON lines is shown as a conversation; the others run in a terminal.
    let conversation = (agents.chat && !assistant.chat.is_empty()).then(|| {
      let mut conversation = Conversation::new(project.clone(), project.clone(), &assistant.id);
      conversation.model = composer.model.and_then(|at| assistant.models.get(at)).map(|choice| choice.name.clone());
      conversation.mode = composer.mode.and_then(|at| assistant.modes.get(at)).map(|choice| choice.name.clone());
      conversation.effort = effort.map(|choice| choice.name.clone());
      conversation.account = account.as_ref().map(|account| account.id.clone());
      conversation
    });
    if conversation.is_some() && message.trim().is_empty() {
      window.push_notification(crate::failure("Write the first message."), cx);
      return;
    }
    if let Some(conversation) = conversation {
      let (terminal_open, side_open) = self.composer.as_ref().map_or((false, false), |composer| (composer.terminal_open, composer.side_open));
      self.clear_composer(window, cx);
      self.begin_chat(conversation, message, window, cx);
      if let Some(chat) = &self.shown_chat {
        chat.update(cx, |chat, _| (chat.terminal_open, chat.side_open) = (terminal_open, side_open));
      }
      return;
    }
    self.run_conversation(project, line(), window, cx);
  }

  /// Opens `folder`, starts a terminal in it and types the line that begins the conversation.
  fn run_conversation(&mut self, folder: PathBuf, line: String, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_composer(window, cx);
    if self.projects.active.as_ref() != Some(&folder) {
      self.focus_handle.focus(window, cx);
      let chosen = folder.clone();
      self.switch_project(window, cx, move |projects| projects.add(chosen));
    }
    // A project opened for the first time gets its first shell from `show_terminal`; otherwise a new tab is made.
    let had_terminal = self.terminal_tabs.get(&folder).is_some_and(|tabs| !tabs.is_empty());
    if had_terminal {
      self.new_terminal(&crate::NewTerminal, window, cx);
    }
    self.show_terminal(window, cx);
    let Some(terminal) = self.terminal_tabs.get(&folder).and_then(|tabs| tabs.tabs.get(tabs.active)).and_then(|node| node.panes().last().cloned())
    else {
      return;
    };
    terminal.update(cx, |terminal, cx| terminal.run_line(&line, cx));
  }

  /// Puts a picture above the message of a new conversation, once, and types its mark where the cursor is.
  pub(super) fn add_composer_picture(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.composer_images.contains(&path) {
      return;
    }
    self.composer_images.push(path);
    let number = self.composer_images.len();
    self.composer_input.update(cx, |input, cx| {
      let value = input.value();
      let before = value.get(..input.cursor()).unwrap_or(&value);
      let typed = crate::image_marks::insertion(before, number);
      input.insert(typed, window, cx);
    });
    cx.notify();
  }

  /// Takes a waiting picture of a new conversation away with its mark.
  fn remove_composer_picture(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(at) = self.composer_images.iter().position(|image| image == path) else { return };
    self.composer_images.remove(at);
    self.composer_input.update(cx, |input, cx| {
      let text = crate::image_marks::removed(&input.value(), at + 1);
      input.set_value(text, window, cx);
    });
    cx.notify();
  }

  /// Takes what was dropped on the window of a new conversation: pictures become thumbnails, other paths become mentions in the text.
  fn drop_on_composer(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
    let Some(folder) = self.composer.as_ref().map(|composer| composer.project.clone()) else { return };
    let mut mentions: Vec<String> = Vec::new();
    let mut pictures: Vec<PathBuf> = Vec::new();
    for path in paths {
      if crate::mentions::is_picture(path) {
        pictures.push(path.clone());
      } else {
        mentions.push(crate::chat::mention_of(path, &folder));
      }
    }
    // The pictures wait as copies kept by the app: the dropped files may be temporary ones that are gone by the time the message is read.
    if !pictures.is_empty() {
      let kept = crate::message_box::keep_pictures(pictures, cx);
      cx.spawn_in(window, async move |this, cx| {
        let kept = kept.await;
        let _ = this.update_in(cx, |this, window, cx| {
          for path in kept {
            this.add_composer_picture(path, window, cx);
          }
        });
      })
      .detach();
    }
    if !mentions.is_empty() {
      self.composer_input.update(cx, |input, cx| {
        let mut text = input.value().trim_end().to_string();
        if !text.is_empty() {
          text.push(' ');
        }
        text.push_str(&mentions.join(" "));
        input.set_value(text, window, cx);
      });
    }
    cx.notify();
  }

  /// Leaves the window of a new conversation, whose message was sent: its draft has become the conversation.
  fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(draft) = self.composer.take().and_then(|composer| composer.draft) {
      self.forget_draft(&draft, cx);
    }
    self.empty_composer(window, cx);
  }

  /// What the card of the model offers in the window of a new conversation, with what the box has chosen.
  pub(super) fn composer_options(&self, composer: &Composer, cx: &App) -> Option<Options> {
    let enabled = self.enabled_assistants(&composer.project, cx);
    let assistant = enabled.iter().find(|assistant| assistant.id == composer.assistant)?.clone();
    let name = |choices: &[Choice], at: Option<usize>| at.and_then(|at| choices.get(at)).map(|choice| choice.name.clone());
    Some(Options {
      model: name(&assistant.models, composer.model),
      effort: name(&assistant.efforts, composer.effort),
      mode: name(&assistant.modes, composer.mode),
      current: assistant.id,
      efforts: assistant.efforts,
      modes: assistant.modes,
      agents: enabled.into_iter().map(|one| AgentModels { id: one.id, name: one.name, icon: one.icon, models: one.models }).collect(),
      reported: String::new(),
      locked: false,
      favorites: self.settings.read(cx).preferences.agents.favorites.clone(),
      search: self.composer_model_search.clone(),
      view: composer.card.clone(),
      can_add: true,
    })
  }

  /// Stars a model of the picker, or takes its star away.
  pub(super) fn toggle_favorite_model(&mut self, key: String, cx: &mut Context<Self>) {
    update_agents(&crate::settings::Store(self.settings.clone()), cx, |agents| toggle_favorite(&mut agents.favorites, key));
    cx.notify();
  }

  /// Applies what was done in the card of the model to the composer.
  fn composer_action(&mut self, action: CardAction, window: &mut Window, cx: &mut Context<Self>) {
    if let CardAction::Favorite(key) = action {
      self.toggle_favorite_model(key, cx);
      return;
    }
    if let CardAction::AddAgent = action {
      if let Some(composer) = &mut self.composer {
        composer.options_open = false;
      }
      self.open_settings_page("Agents", window, cx);
      return;
    }
    let agents = self.settings.read(cx).preferences.agents.clone();
    let Some(composer) = self.composer.as_mut() else { return };
    let find = |id: &str| enabled(&agents).into_iter().find(|assistant| assistant.id == id);
    match action {
      CardAction::Model { agent, name } => {
        let Some(assistant) = find(&agent) else { return };
        // Reasoning and modes belong to one assistant, so another one starts from its own defaults.
        if composer.assistant != agent {
          composer.assistant = agent;
          composer.effort = None;
          composer.mode = default_mode(&assistant, &agents);
        }
        composer.model = name.and_then(|name| named(&assistant.models, &name));
        // A level the new model does not take goes back to the default.
        let levels = composer.model.and_then(|at| assistant.models.get(at)).map(|model| model.levels.as_slice()).unwrap_or_default();
        let effort = composer.effort.and_then(|at| assistant.efforts.get(at));
        if !levels.is_empty() && effort.is_some_and(|effort| !levels.contains(&effort.name)) {
          composer.effort = None;
        }
      }
      CardAction::Effort(name) => {
        composer.effort = find(&composer.assistant).zip(name).and_then(|(assistant, name)| named(&assistant.efforts, &name));
      }
      CardAction::Mode(name) => {
        composer.mode = find(&composer.assistant).zip(name).and_then(|(assistant, name)| named(&assistant.modes, &name));
      }
      CardAction::Show(tab) => composer.card.tab = Some(tab),
      CardAction::Permissions(open) => composer.card.permissions_open = open,
      CardAction::ShowMore => composer.card.more = true,
      CardAction::Favorite(_) | CardAction::AddAgent => {}
    }
    // The choices belong to the draft as much as its words.
    self.keep_draft(cx);
    cx.notify();
  }

  /// The callback of the card and of the permissions under the box.
  fn composer_actions(workspace: Entity<Workspace>) -> OnAction {
    Rc::new(move |action, window, cx| workspace.update(cx, |this, cx| this.composer_action(action, window, cx)))
  }

  /// The permissions of the conversation being written, as a button under the box that opens them.
  pub(super) fn render_permissions(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let options = self.composer_options(composer, cx).filter(|options| !options.modes.is_empty())?;
    let workspace = cx.entity();
    let trigger = permissions_trigger("composer-permissions", &options, cx);
    let popover = Popover::new("composer-permissions-popover")
      .anchor(Anchor::BottomRight)
      .p_0()
      .rounded_md()
      .open(composer.permissions_open)
      .on_open_change({
        let workspace = workspace.clone();
        move |open, _, cx| {
          let open = *open;
          workspace.update(cx, |this, cx| {
            if let Some(composer) = &mut this.composer {
              composer.permissions_open = open;
            }
            cx.notify();
          })
        }
      })
      .trigger(trigger)
      .content(move |_, _, cx| {
        let on_action = Self::composer_actions(workspace.clone());
        workspace.update(cx, |this, cx| {
          let options = this.composer.as_ref().and_then(|composer| this.composer_options(composer, cx));
          options.map_or_else(div, |options| permissions_panel(&options, on_action, cx))
        })
      });
    Some(popover.into_any_element())
  }

  /// The question over the box. The project's name is the button that changes the project.
  fn render_question(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let workspace = cx.entity();
    // A conversation in the folder of project-less threads has no project to name.
    let without_project = composer.project == super::navigator::threads_dir();
    let projects: Vec<(PathBuf, String)> = self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
    let name = self.projects.projects.iter().find(|project| project.path == composer.project).map(Project::name).unwrap_or_default();
    let trigger = match without_project {
      true => Button::new("composer-project").ghost().small().label("Choose a project").text_color(muted),
      false => Button::new("composer-project").ghost().h_auto().px_1().child(div().text_3xl().font_weight(FontWeight::SEMIBOLD).child(name)),
    };
    let picker = trigger.cursor_pointer().tooltip("Change the project").native_dropdown_menu({
      let current = composer.project.clone();
      move |mut menu, _, _| {
        for (path, name) in &projects {
          let (workspace, path) = (workspace.clone(), path.clone());
          menu = menu.item(
            PopupMenuItem::new(name.clone())
              .checked(current == path)
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.open_composer(path.clone(), window, cx))),
          );
        }
        let entry = |label: &'static str, icon: &'static str, mode: SetupMode| {
          let workspace = workspace.clone();
          PopupMenuItem::new(label)
            .icon(Icon::empty().path(icon))
            .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.show_project_setup(Some(mode), window, cx)))
        };
        menu.separator().item(entry("Open folder…", "icons/folder-input.svg", SetupMode::Import)).item(entry(
          "Clone from URL…",
          "icons/git-fork.svg",
          SetupMode::Clone,
        ))
      }
    });
    let title = |text: &'static str| div().text_3xl().child(text);
    if without_project {
      return v_flex().items_center().gap_2().pb_2().child(title("What should we work on?")).child(picker).into_any_element();
    }
    v_flex()
      .items_center()
      .gap_2()
      .pb_2()
      .child(h_flex().items_center().child(title("What should we build in")).child(div().pl_1().child(picker)).child(title("?")))
      // A way out for a question that belongs to no project.
      .child(
        Button::new("composer-no-project")
          .ghost()
          .small()
          .cursor_pointer()
          .label("or start without a project")
          .text_color(muted)
          .on_click(cx.listener(|this, _, window, cx| this.new_thread_without_project(window, cx))),
      )
      .into_any_element()
  }

  /// Reads whose sign-in each account is, off the interface thread. Only agents with a second account are read, as the choice is
  /// shown for them alone; a simulated run never looks at the real sign-ins.
  pub(super) fn read_account_names(&mut self, cx: &mut Context<Self>) {
    if ws_simulations::is_active(cx) {
      return;
    }
    let accounts = &self.settings.read(cx).preferences.agents.accounts;
    // The added accounts and, once for each of their agents, the agent's own sign-in.
    let mut asked: Vec<(AccountKey, Option<PathBuf>)> = Vec::new();
    for account in accounts {
      let own = (account.agent.clone(), None);
      if !asked.iter().any(|(key, _)| *key == own) {
        asked.push((own, None));
      }
      asked.push(((account.agent.clone(), Some(account.id.clone())), Some(account.folder())));
    }
    if asked.is_empty() {
      return;
    }
    let work = cx.background_executor().spawn(async move {
      asked
        .into_iter()
        .filter_map(|(key, folder)| {
          let name = read_name(&key.0, &sign_in_file(&key.0, folder)?)?;
          Some((key, name))
        })
        .collect()
    });
    self._account_names = cx.spawn(async move |this, cx| {
      let names = work.await;
      let _ = this.update(cx, |this, cx| {
        this.account_names = names;
        cx.notify();
      });
    });
  }

  /// The choice of sign-in beside the model, offered once the assistant has a second account. People are shown by their masked
  /// name, so that neither a name nor an email can be read off a shared screen.
  fn account_picker(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let agents = &self.settings.read(cx).preferences.agents;
    // An account whose name is not known, or not read yet, keeps its label with any email in it masked.
    let shown = |id: Option<String>, label: &str| {
      let name = self.account_names.get(&(composer.assistant.clone(), id.clone()));
      (id, name.map_or_else(|| masked_label(label), |name| masked(name)))
    };
    let added: Vec<(Option<String>, String)> = agents
      .accounts
      .iter()
      .filter(|account| account.agent == composer.assistant)
      .map(|account| shown(Some(account.id.clone()), &account.name))
      .collect();
    if added.is_empty() {
      return None;
    }
    let chosen = composer_account(composer, agents, &composer.assistant).map(|account| account.id.clone());
    let (ids, labels): (Vec<_>, Vec<_>) = std::iter::once(shown(None, "Built-in")).chain(added).unzip();
    let choices: Vec<(Option<String>, String)> = ids.into_iter().zip(told_apart(labels)).collect();
    let label = choices.iter().find(|(id, _)| *id == chosen).map_or_else(String::new, |(_, name)| name.clone());
    let workspace = cx.entity();
    Some(
      Button::new("composer-account")
        .ghost()
        .small()
        .cursor_pointer()
        .label(label)
        .dropdown_caret(true)
        .tooltip("Account")
        .native_dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
          for (id, name) in &choices {
            let (workspace, id, picked) = (workspace.clone(), id.clone(), *id == chosen);
            menu = menu.item(PopupMenuItem::new(name.clone()).checked(picked).on_click(move |_, _, cx| {
              workspace.update(cx, |this, cx| {
                if let Some(composer) = &mut this.composer {
                  composer.account = Some(id.clone());
                }
                this.keep_draft(cx);
                cx.notify();
              })
            }));
          }
          menu
        })
        .into_any_element(),
    )
  }

  /// The whole window of a new conversation: the question, the message box with the model and its options, and where it starts.
  pub(super) fn render_composer(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(composer) = self.composer.as_ref() else { return div().into_any_element() };
    let workspace = cx.entity();
    let written = !self.composer_input.read(cx).value().trim().is_empty() || !self.composer_images.is_empty();
    // The model button with its card, then the send button; the paperclip is at the left.
    let model = self.composer_options(composer, cx).map(|options| {
      let (opened, content) = (workspace.downgrade(), workspace.clone());
      options_button(
        "composer-model",
        options,
        composer.options_open,
        move |open, _, cx| {
          let _ = opened.update(cx, |this, cx| {
            if let Some(composer) = &mut this.composer {
              composer.options_open = open;
              composer.card = CardView::default();
            }
            cx.notify();
          });
        },
        move |_, cx| {
          let on_action = Self::composer_actions(content.clone());
          content.update(cx, |this, cx| {
            let options = this.composer.as_ref().and_then(|composer| this.composer_options(composer, cx));
            options.map_or_else(div, |options| options_card(&options, on_action, cx))
          })
        },
        cx,
      )
    });
    let folder = composer.project.clone();
    let input = self.composer_input.clone();
    let attach = attach_button(
      "composer-attach",
      move |directories, window, cx| crate::chat::mention_files(input.clone(), folder.clone(), directories, window, cx),
      cx,
    );
    let send = crate::message_box::send_button(
      "composer-send",
      written,
      "Start the conversation",
      cx.listener(|this, _, window, cx| this.start_conversation(window, cx)),
      cx,
    );
    // The dropped pictures wait above the text as thumbnails, each with a cross.
    let pictures = (!self.composer_images.is_empty()).then(|| {
      let tiles = self.composer_images.iter().enumerate().map(|(at, path)| {
        let removed = path.clone();
        crate::message_box::picture_tile(
          "composer",
          path,
          at + 1,
          cx.listener(move |this, _, window, cx| this.remove_composer_picture(&removed, window, cx)),
          None,
          cx,
        )
      });
      h_flex().gap_2().flex_wrap().items_center().pb_1().children(tiles).into_any_element()
    });
    let message = div().w_full().max_w(rems(46.)).child(message_card_with(
      pictures,
      &self.composer_input,
      attach,
      h_flex().gap_1().items_center().children(self.account_picker(composer, cx)).children(model).child(send),
      window,
      cx,
    ));
    v_flex()
      .id("composer-view")
      .size_full()
      .overflow_hidden()
      // Pictures dropped on the window wait above the text; other files and folders become mentions in it.
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.drop_on_composer(paths.paths(), window, cx)))
      .child(
        v_flex()
          .flex_1()
          .min_h_0()
          .w_full()
          .items_center()
          .justify_center()
          .gap_3()
          .px_6()
          .child(self.render_question(composer, cx))
          .child(message)
          .child(self.render_places(composer, cx)),
      )
      .into_any_element()
  }
}

impl Workspace {
  /// The row over a new conversation that says where it will be: the project and "New thread".
  fn render_composer_path(&self, composer: &Composer, cx: &App) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let project = self.projects.projects.iter().find(|project| project.path == composer.project);
    h_flex()
      .flex_none()
      .h_10()
      .px_4()
      .gap_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .children(self.project_mark(&composer.project, cx))
      .child(div().min_w_0().truncate().text_color(muted).child(project.map_or_else(|| "No project".to_string(), |project| project.name())))
      .child(div().text_color(muted).child("/"))
      .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child("New thread"))
  }

  /// The switches of the terminal drawer and the right panel for a new conversation, at the end of the title band.
  pub(super) fn composer_layout_buttons(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let composer = self.composer.as_ref()?;
    Some(
      h_flex()
        .gap_1()
        .items_center()
        .child(layout_switch("composer-card-button", "icons/layout-list.svg", composer.card_open, "Toggle project card").on_click(cx.listener(
          |this, _, _, cx| {
            if let Some(composer) = &mut this.composer {
              composer.card_open = !composer.card_open;
              cx.notify();
            }
          },
        )))
        .child(
          layout_switch("composer-terminal-button", "icons/panel-bottom.svg", composer.terminal_open, "Toggle terminal drawer")
            .on_click(cx.listener(|this, _, window, cx| this.toggle_composer_terminal(window, cx))),
        )
        .child(layout_switch("composer-side-button", "icons/panel-right.svg", composer.side_open, "Toggle right panel").on_click(cx.listener(
          |this, _, _, cx| {
            if let Some(composer) = &mut this.composer {
              composer.side_open = !composer.side_open;
              cx.notify();
            }
          },
        )))
        .into_any_element(),
    )
  }

  /// Opens or closes the terminal drawer of a new conversation; opening it starts a shell in the chosen project when there is none.
  pub(super) fn toggle_composer_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = &self.composer else { return };
    let (open, project) = (!composer.terminal_open, composer.project.clone());
    if open && !self.projects.projects.iter().any(|entry| entry.path == project) {
      window.push_notification(Notification::info("Choose a project to show its terminal."), cx);
      return;
    }
    if open {
      self.open_chat_project(project, window, cx);
    }
    if let Some(composer) = &mut self.composer {
      composer.terminal_open = open;
    }
    // An open drawer shows what it has, or offers what it can open; nothing is started by opening it.
    if open {
      self.focus_terminal(window, cx);
    }
    cx.notify();
  }

  /// The window of a new conversation with its terminal drawer under it and its panel at the right, laid out as a conversation's.
  pub(super) fn render_composer_with_panels(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(composer) = self.composer.as_ref() else { return div().into_any_element() };
    let (terminal_open, side_open) = (composer.terminal_open, composer.side_open);
    let rem = window.rem_size();
    let card = self.render_composer_card(cx);
    // The row that names the new conversation runs over the whole width; the card stands under its line, as a conversation's does.
    let page = v_flex()
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(self.render_composer_path(composer, cx))
      .child(
        h_flex()
          .flex_1()
          .min_h_0()
          .items_start()
          .child(div().flex_1().min_w_0().h_full().child(self.render_composer(window, cx)))
          // The gap around the card equals the one at its right, as beside a running conversation. The column scrolls, so a card
          // taller than the page never runs over the terminal under it.
          .children(card.map(|card| div().id("composer-card").flex_none().h_full().overflow_y_scroll().w(rems(17.)).py_3().pr_3().child(card))),
      )
      .into_any_element();
    let above = if side_open {
      let close = cx.entity();
      let panel = div().relative().size_full().child(self.render_side_panel(cx)).child(div().absolute().top_1().right_2().child(
        super::device_pane::side_close_button(move |_, _, cx| {
          close.update(cx, |this, cx| {
            if let Some(composer) = &mut this.composer {
              composer.side_open = false;
              cx.notify();
            }
          })
        }),
      ));
      h_resizable("composer-side-split")
        .child(resizable_panel().size_range(rem * 22.0..Pixels::MAX).child(page))
        .child(resizable_panel().size(rem * 22.).size_range(rem * 18.0..Pixels::MAX).child(panel))
        .into_any_element()
    } else {
      page
    };
    self.with_terminal_drawer(above, terminal_open, rem, cx)
  }

  /// The project's actions, branch and servers beside a new conversation; `None` without a project or while it is closed.
  fn render_composer_card(&self, cx: &mut Context<Self>) -> Option<Div> {
    let composer = self.composer.as_ref().filter(|composer| composer.card_open)?;
    let root = composer.project.clone();
    self.projects.projects.iter().find(|project| project.path == root)?;
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let workspace = cx.entity().downgrade();
    let project = root.clone();
    let act: CardAct = Rc::new(move |request, window, cx| {
      let _ = workspace.update(cx, |this, cx| this.card_request(project.clone(), request, window, cx));
    });
    let branch = crate::chat::Chat::branch(&root).map(|branch| {
      h_flex()
        .gap_2p5()
        .px_2()
        .py_0p5()
        .items_center()
        .child(Icon::empty().path("icons/git-branch.svg").size_4().flex_none().text_color(muted))
        .child(div().min_w_0().truncate().child(branch))
    });
    let section = |title: &'static str| {
      v_flex().p_1p5().border_color(palette.border).child(div().px_2().pb_0p5().text_size(FONT_SIZE_SM).text_color(muted).child(title))
    };
    Some(
      side_card(cx)
        .child(section("Actions").children(action_rows(self.actions_of(&root), act.clone(), cx)))
        .children(branch.map(|branch| section("Repository").border_t_1().child(branch)))
        .children(server_rows(&self.servers, act, cx).map(|rows| v_flex().p_1p5().border_t_1().border_color(palette.border).child(rows))),
    )
  }
}

/// The added account a conversation written in the box starts on; `None` is the agent's own sign-in.
pub(super) fn composer_account<'a>(composer: &Composer, agents: &'a AgentPreferences, assistant: &str) -> Option<&'a AgentAccount> {
  match &composer.account {
    None => agents.selected_account(assistant),
    // An account picked before the assistant was changed does not belong to it.
    Some(picked) => picked.as_deref().and_then(|id| agents.account(id)).filter(|account| account.agent == assistant),
  }
}
