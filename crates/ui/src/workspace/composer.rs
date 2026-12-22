//! The window a new conversation starts in: what to build, with which assistant, in which project, and in the project's folder or
//! a new worktree of it. Sending opens a terminal there and runs the assistant with the message.

use super::*;
use crate::message_box::{attach_button, message_card_with};
use crate::model_card::{
  options_button, options_card, permissions_panel, permissions_trigger, toggle_favorite, AgentModels, CardAction, CardView, OnAction, Options,
};
use crate::{
  agent_settings::update_agents,
  assistants::{command_line, default_mode, enabled, named, quoted, Assistant, Choice},
  branch_name::{next_number, project_code},
  project_setup::SetupMode,
};
use gpui_kit::component::{menu::PopupMenuItem, popover::Popover};
use std::rc::Rc;
use std::time::{Duration, Instant};
use ws_conversation::Conversation;
use ws_git::BranchEntry;
use ws_storage::{AgentAccount, AgentPreferences};

/// The choices of the conversation being written.
pub(super) struct Composer {
  pub project: PathBuf,
  /// The id of the chosen assistant.
  pub assistant: String,
  /// Start in a new worktree instead of the project's folder.
  pub worktree: bool,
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
  /// The branch a new worktree starts from; `None` is what is checked out.
  pub base: Option<String>,
  /// The local branches of the project, once they are read.
  pub branches: Vec<BranchEntry>,
  /// The list of branches is open.
  pub branch_open: bool,
  /// The new worktree being made, from sending until the conversation starts.
  pub progress: Option<Progress>,
}

/// The steps of making a worktree and how long each finished one took.
pub(super) struct Progress {
  pub branch: String,
  pub from: String,
  pub started: Instant,
  pub done: Vec<Duration>,
}

/// The steps shown while a worktree is made, in their order.
const STEPS: [&str; 3] = ["Preparing", "Checking branch name", "Creating git worktree"];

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

  /// Opens the window for a new conversation in `project`.
  pub(super) fn open_composer(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let previous = self.composer.as_ref().map(|composer| composer.assistant.clone());
    let agents = self.settings.read(cx).preferences.agents.clone();
    crate::model_discovery::refresh(&agents, cx);
    let offered = self.enabled_assistants(&project, cx);
    let found = |id: &String| offered.iter().find(|assistant| &assistant.id == id);
    let assistant = previous.as_ref().and_then(found).or_else(|| found(&agents.default_agent)).or_else(|| offered.first()).cloned();
    let (model, mode) = assistant
      .as_ref()
      .map_or((None, None), |assistant| (named(&assistant.models, &agents.provider(&assistant.id).model), default_mode(assistant, &agents)));
    let assistant = assistant.map(|assistant| assistant.id).unwrap_or_default();
    self.leave_settings();
    // Every conversation gets a branch of its own where the project can have one; a folder without a commit cannot.
    let worktree = agents.worktree && ws_git::head_commit_id(&project).is_ok();
    let root = project.clone();
    self.composer = Some(Composer {
      project,
      assistant,
      worktree,
      model,
      mode,
      effort: None,
      options_open: false,
      card: CardView::default(),
      permissions_open: false,
      account: None,
      base: None,
      branches: Vec::new(),
      branch_open: false,
      progress: None,
    });
    self.composer_branch_search.update(cx, |search, cx| search.set_value("", window, cx));
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        // Only local branches can start a worktree here.
        let mut entries = ws_git::branch_entries(&root).unwrap_or_default();
        entries.retain(|entry| entry.remote.is_none());
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.time));
        entries
      }
    });
    cx.spawn(async move |this, cx| {
      let branches = work.await;
      let _ = this.update(cx, |this, cx| {
        if let Some(composer) = this.composer.as_mut().filter(|composer| composer.project == root) {
          composer.branches = branches;
          cx.notify();
        }
      });
    })
    .detach();
    let input = self.composer_input.clone();
    window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    cx.notify();
  }

  /// Starts the conversation that was written: in a new worktree first when that was asked for.
  pub(super) fn start_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = self.composer.as_ref().filter(|composer| composer.progress.is_none()) else { return };
    let (project, chosen, worktree) = (composer.project.clone(), composer.assistant.clone(), composer.worktree);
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
    let base = composer.base.clone();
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
    let line = |setup: &str| {
      let mut command = assistant.clone();
      command.program = format!("{}{}", prefix.as_deref().unwrap_or_default(), assistant.program);
      command_line(&command, &options.iter().collect::<Vec<_>>(), &message, setup)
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
    if !worktree {
      if let Some(conversation) = conversation {
        self.clear_composer(window, cx);
        self.begin_chat(conversation, message, window, cx);
        return;
      }
      self.run_conversation(project, line(""), window, cx);
      return;
    }
    let setup = self.projects.projects.iter().find(|entry| entry.path == project).map(|entry| entry.worktree_setup.clone()).unwrap_or_default();
    let folder = project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = ws_storage::data_dir().join("worktrees").join(&folder);
    let wanted = project_code(&folder);
    let line = line(&setup);
    let chat_setup = conversation.is_some().then(|| setup.clone());
    let from = base.clone().or_else(|| self.current_branch(&project)).unwrap_or_else(|| "HEAD".into());
    if let Some(composer) = &mut self.composer {
      composer.progress = Some(Progress { branch: wanted.clone(), from, started: Instant::now(), done: Vec::new() });
    }
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
      let prepare = {
        let parent = parent.clone();
        cx.background_executor().spawn(async move { std::fs::create_dir_all(parent).map_err(|error| error.to_string()) })
      };
      // The project's code with the next number that no branch or folder has.
      let made = match step(&this, cx, prepare).await {
        Ok(()) => {
          let (project, parent) = (project.clone(), parent.clone());
          let work = cx.background_executor().spawn(async move { free_name(&project, &parent, &wanted) });
          step(&this, cx, work).await
        }
        Err(error) => Err(error),
      };
      let made = match made {
        Ok(branch) => {
          let target = parent.join(&branch);
          let _ = this.update(cx, |this, cx| {
            if let Some(progress) = this.composer.as_mut().and_then(|composer| composer.progress.as_mut()) {
              progress.branch = branch.clone();
              cx.notify();
            }
          });
          let work = cx.background_executor().spawn(async move {
            let head = match &base {
              Some(base) => ws_git::branch_commit_id(&project, base)?,
              None => ws_git::head_commit_id(&project)?,
            };
            // A conversation gets its branch only once it changes code. A terminal cannot tell when that happens, so it has one at once.
            let path = if chat_setup.is_some() {
              ws_git::add_detached_worktree(&project, &target, &head)?
            } else {
              ws_git::add_worktree_at_commit(&project, &target, &branch, &head)?
            };
            // A terminal runs the setup itself; a conversation has none, so it runs here. A failure is reported and the work goes on.
            let problem = chat_setup.as_ref().and_then(|command| super::worktrees::run_worktree_command(command, &path).err());
            // Read after the setup, so that what it wrote is not taken for the assistant's work.
            let pending = match chat_setup {
              Some(_) => Some(ws_conversation::PendingBranch { name: branch, base: head, baseline: ws_git::local_changes(&path)? }),
              None => None,
            };
            Ok((path, problem, pending))
          });
          step(&this, cx, work).await
        }
        Err(error) => Err(error),
      };
      let _ = this.update_in(cx, |this, window, cx| match made {
        Ok((path, problem, pending)) => {
          if let Some(problem) = problem {
            window.push_notification(crate::failure(format!("The worktree's setup command failed: {problem}")), cx);
          }
          // In the background: the conversation does not wait for the copy.
          let folder = path.clone();
          cx.background_executor().spawn(async move { share_build_cache(&folder) }).detach();
          match conversation {
            Some(mut conversation) => {
              conversation.folder = path;
              conversation.pending_branch = pending;
              this.clear_composer(window, cx);
              this.refresh_worktree_parents();
              this.load_project_status(cx);
              this.begin_chat(conversation, message, window, cx);
            }
            None => this.run_conversation(path, line, window, cx),
          }
        }
        Err(error) => {
          // The message is still there to send again.
          if let Some(composer) = &mut this.composer {
            composer.progress = None;
          }
          window.push_notification(crate::failure(format!("Could not create the worktree: {error}")), cx);
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// The branch checked out in a project, as far as it has been read.
  fn current_branch(&self, project: &Path) -> Option<String> {
    match &self.git {
      Some(git) if self.projects.active.as_deref() == Some(project) => Some(git.branch.clone()),
      _ => self.project_branches.get(project).cloned(),
    }
  }

  /// Opens `folder`, starts a terminal in it and types the line that begins the conversation.
  fn run_conversation(&mut self, folder: PathBuf, line: String, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_composer(window, cx);
    if self.projects.active.as_ref() != Some(&folder) {
      self.focus_handle.focus(window, cx);
      let chosen = folder.clone();
      self.switch_project(window, cx, move |projects| projects.add(chosen));
    }
    self.refresh_worktree_parents();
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
      cx.spawn(async move |this, cx| {
        let kept = kept.await;
        let _ = this.update(cx, |this, cx| {
          for path in kept {
            if !this.composer_images.contains(&path) {
              this.composer_images.push(path);
            }
          }
          cx.notify();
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

  /// Leaves the window of a new conversation and empties its message.
  fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.composer = None;
    self.composer_images.clear();
    self.composer_input.update(cx, |input, cx| input.set_value("", window, cx));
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
      .rounded_xl()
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
    let picker = trigger.cursor_pointer().tooltip("Change the project").dropdown_menu({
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

  /// The choice of sign-in beside the model, offered once the assistant has a second account.
  fn account_picker(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let agents = &self.settings.read(cx).preferences.agents;
    let added: Vec<(Option<String>, String)> = agents
      .accounts
      .iter()
      .filter(|account| account.agent == composer.assistant)
      .map(|account| (Some(account.id.clone()), account.name.clone()))
      .collect();
    if added.is_empty() {
      return None;
    }
    let chosen = composer_account(composer, agents, &composer.assistant).map(|account| account.id.clone());
    let choices: Vec<(Option<String>, String)> = std::iter::once((None, "Built-in".to_string())).chain(added).collect();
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
        .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
          for (id, name) in &choices {
            let (workspace, id, picked) = (workspace.clone(), id.clone(), *id == chosen);
            menu = menu.item(PopupMenuItem::new(name.clone()).checked(picked).on_click(move |_, _, cx| {
              workspace.update(cx, |this, cx| {
                if let Some(composer) = &mut this.composer {
                  composer.account = Some(id.clone());
                }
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
    if let Some(progress) = &composer.progress {
      return render_progress(progress, cx);
    }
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
      let tiles = self.composer_images.iter().map(|path| {
        let removed = path.clone();
        crate::message_box::picture_tile(
          "composer",
          path,
          cx.listener(move |this, _, _, cx| {
            this.composer_images.retain(|image| image != &removed);
            cx.notify();
          }),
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
    div()
      .id("composer-view")
      .size_full()
      .overflow_hidden()
      .bg(crate::theme::surface(cx.theme().background, cx))
      // Pictures dropped on the window wait above the text; other files and folders become mentions in it.
      .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.drop_on_composer(paths.paths(), window, cx)))
      .child(
        v_flex()
          .size_full()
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

/// The added account a conversation written in the box starts on; `None` is the agent's own sign-in.
fn composer_account<'a>(composer: &Composer, agents: &'a AgentPreferences, assistant: &str) -> Option<&'a AgentAccount> {
  match &composer.account {
    None => agents.selected_account(assistant),
    // An account picked before the assistant was changed does not belong to it.
    Some(picked) => picked.as_deref().and_then(|id| agents.account(id)).filter(|account| account.agent == assistant),
  }
}

/// Copies the main checkout's build cache into a new worktree. It only saves time, so a failure leaves a normal cold build.
fn share_build_cache(worktree: &Path) {
  let invocation =
    ws_process::Invocation::new("bash").args(["-c", include_str!("share_build_cache.sh")]).current_dir(worktree).timeout(Duration::from_secs(600));
  // The run is written to the activity log, where a failure can be read.
  let _ = ws_process::run(&invocation, None);
}

/// The next branch of a project's code (`gc-3`), counting the branches it has and the worktree folders beside them.
pub(super) fn free_name(project: &Path, parent: &Path, code: &str) -> Result<String, String> {
  let branches = ws_git::branch_entries(project)?;
  let folders: Vec<String> =
    std::fs::read_dir(parent).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
  let taken = branches.iter().map(|branch| branch.name.rsplit('/').next().unwrap_or_default()).chain(folders.iter().map(String::as_str));
  let first = next_number(code, taken);
  let mut problem = String::new();
  for number in first..first.saturating_add(100) {
    let name = format!("{code}-{number}");
    match ws_git::check_new_branch(project, &name) {
      Ok(_) if !parent.join(&name).exists() => return Ok(name),
      Ok(_) => {}
      Err(error) => problem = error,
    }
  }
  Err(if problem.is_empty() { format!("No free name for a branch like {code}.") } else { problem })
}

/// Waits for one step of making a worktree and records how long it took.
async fn step<T: 'static>(this: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext, work: Task<Result<T, String>>) -> Result<T, String> {
  let began = Instant::now();
  let result = work.await?;
  let _ = this.update(cx, |this, cx| {
    if let Some(progress) = this.composer.as_mut().and_then(|composer| composer.progress.as_mut()) {
      progress.done.push(began.elapsed());
      cx.notify();
    }
  });
  Ok(result)
}

/// The screen of a worktree being made: what is created, from where, and the steps.
fn render_progress(progress: &Progress, cx: &App) -> AnyElement {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let rows = STEPS.iter().enumerate().map(|(at, label)| {
    let took = progress.done.get(at);
    let mark = match (took, at == progress.done.len()) {
      (Some(_), _) => Icon::new(IconName::CircleCheck).size_4().text_color(cx.theme().success).into_any_element(),
      (None, true) => Spinner::new().small().into_any_element(),
      (None, false) => div().size_4().into_any_element(),
    };
    h_flex()
      .gap_3()
      .items_center()
      .child(mark)
      .child(Label::new(*label).flex_1())
      .children(took.map(|took| Label::new(format!("{:.1}s", took.as_secs_f32())).text_xs().text_color(muted)))
  });
  let seconds = progress.started.elapsed().as_secs();
  v_flex()
    .size_full()
    .items_center()
    .justify_center()
    .bg(crate::theme::surface(cx.theme().background, cx))
    .child(
      v_flex()
        .w_full()
        .max_w(rems(30.))
        .gap_3()
        .px_6()
        .child(
          h_flex()
            .justify_between()
            .child(Label::new("Creating worktree").text_lg().font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(format!("{}:{:02}", seconds / 60, seconds % 60)).text_color(muted)),
        )
        .child(Label::new(format!("{} from {}", progress.branch, progress.from)).text_color(muted))
        .child(v_flex().p_4().gap_3().rounded_lg().border_1().border_color(palette.border).children(rows)),
    )
    .into_any_element()
}
