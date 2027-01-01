//! The window a new conversation starts in: what to build, with which assistant and in which project. Sending starts the
//! conversation in the project's folder, or runs the assistant in a terminal there.

use super::*;
use crate::chat::box_strip;
use crate::components::{layout_switch, status_mark, terminal_switch};
use crate::menu::MenuButton as _;
use crate::message_box::{message_card_with, plus_button};
use crate::model_card::{options_button, options_card, permissions_button, toggle_favorite, AgentModels, CardAction, CardView, OnAction, Options};
use crate::strings::{tr, trf};
use crate::{
  account_names::{read_name, sign_in_file, AccountNames},
  agent_accounts::Key as AccountKey,
  agent_settings::update_agents,
  assistants::{command_line, default_mode, enabled, named, quoted, Assistant, Choice},
  project_setup::SetupMode,
};
use gpui_kit::component::input::{Copy, Cut, Enter, Escape, InlineTokenHoverEvent, MoveDown, MoveUp};
use gpui_kit::component::{
  menu::PopupMenuItem,
  resizable::{h_resizable, resizable_panel},
};
use std::rc::Rc;
use ws_conversation::Conversation;
use ws_storage::{AgentAccount, AgentPreferences};

/// The choices of the conversation being written.
pub(super) struct Composer {
  pub project: PathBuf,
  /// The project suggestions for the hash-prefixed word currently being typed.
  project_menu: Option<ProjectMenu>,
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
  /// The sign-in picked for this conversation, by the id of an added account (`Some(None)` is the agent's own); `None` follows
  /// the one marked in Settings.
  pub account: Option<Option<String>>,
}

/// The matches for a project query and the row selected by the keyboard.
struct ProjectMenu {
  token: Range<usize>,
  query: String,
  projects: Vec<(PathBuf, String)>,
  active: usize,
  scroll: ScrollHandle,
}

/// Finds a single hash-prefixed word ending at the cursor. A space after the hash starts ordinary text, as in Markdown headings.
fn project_query(text: &str, cursor: usize) -> Option<(Range<usize>, &str)> {
  let before = text.get(..cursor)?;
  // Only offer to replace a complete word, so a suffix after the cursor cannot be left behind.
  if text[cursor..].chars().next().is_some_and(|next| !next.is_whitespace()) {
    return None;
  }
  let word = before.split(char::is_whitespace).next_back()?;
  let query = word.strip_prefix('#')?;
  (!query.contains('#')).then_some((cursor - word.len()..cursor, query))
}

impl Workspace {
  /// The assistants the project has not switched off.
  pub(super) fn enabled_assistants(&self, project: &Path, cx: &App) -> Vec<Assistant> {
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
      project_menu: None,
      draft,
      assistant,
      model,
      mode,
      effort: None,
      options_open: false,
      card: CardView::default(),
      account: None,
    });
    self.read_composer_branch(cx);
    if let Some(project) = self.composer.as_ref().map(|composer| composer.project.clone()) {
      self.read_shared_actions(project, cx);
    }
    self.check_bases(cx);
    self.read_composer_branch(cx);
    // The draft follows to the chosen project.
    self.keep_draft(cx);
    // An open drawer follows too, since its shells belong to the project.
    if self.drawer_open {
      if let Some(project) = self.composer.as_ref().map(|composer| composer.project.clone()) {
        self.open_chat_project(project, window, cx);
      }
    }
    let input = self.composer_input.clone();
    window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    cx.notify();
  }

  /// Refreshes project suggestions from the same list as the new-conversation project button.
  pub(super) fn refresh_composer_projects(&mut self, cx: &mut Context<Self>) {
    let input = self.composer_input.read(cx);
    let text = input.value();
    let menu = project_query(&text, input.cursor()).and_then(|(token, query)| {
      let projects: Vec<_> = self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
      let matches = ws_index::fuzzy::rank(query, projects.iter().map(|(_, name)| name.as_str()), projects.len());
      let projects = matches.into_iter().map(|index| projects[index].clone()).collect::<Vec<_>>();
      (!projects.is_empty()).then(|| ProjectMenu { token, query: query.to_string(), projects, active: 0, scroll: ScrollHandle::new() })
    });
    // Other pages share the workspace, so only the new-conversation box can own a project menu.
    if let Some(composer) = &mut self.composer {
      if menu.is_some() || composer.project_menu.is_some() {
        composer.project_menu = menu;
        cx.notify();
      }
    }
  }

  /// Moves the selection and keeps the active project visible in the list.
  fn move_composer_project(&mut self, step: isize, cx: &mut Context<Self>) {
    if let Some(menu) = self.composer.as_mut().and_then(|composer| composer.project_menu.as_mut()) {
      menu.active = menu.active.saturating_add_signed(step).min(menu.projects.len() - 1);
      menu.scroll.scroll_to_item(menu.active);
      cx.notify();
      cx.stop_propagation();
    }
  }

  /// Writes the selected project in place of the query. The conversation stays in its own project.
  fn choose_composer_project(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = &mut self.composer else { return };
    let Some(menu) = composer.project_menu.take() else { return };
    cx.notify();
    let Some((project, name)) = menu.projects.get(index) else { return };
    let input = self.composer_input.read(cx);
    let mut text = input.value().to_string();
    // A cursor move or an edit after the menu opened must not replace unrelated text.
    if project_query(&text, input.cursor()) != Some((menu.token.clone(), menu.query.as_str())) {
      return;
    }
    let written = format!("{} ", crate::project_marks::mark(name, project));
    let cursor = menu.token.start + written.len();
    text.replace_range(menu.token, &written);
    self.composer_input.update(cx, |input, cx| {
      input.set_value(text, window, cx);
      input.set_selected_range(cursor..cursor, cx);
    });
    self.keep_draft(cx);
  }

  /// Draws the matching projects above the new-conversation box.
  fn render_composer_projects(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let menu = composer.project_menu.as_ref()?;
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let rows = menu.projects.iter().enumerate().map(|(index, (path, name))| {
      h_flex()
        .id(SharedString::from(format!("composer-project-match-{}", path.display())))
        .flex_none()
        .h_8()
        .px_2()
        .gap_2()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .when(index == menu.active, |row| row.bg(palette.hover))
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path("icons/folder.svg").size_4())
        .child(Label::new(name.clone()).text_sm().font_weight(FontWeight::MEDIUM))
        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(display_path(path)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| this.choose_composer_project(index, window, cx)))
    });
    Some(
      div()
        .absolute()
        .bottom(relative(1.))
        .left_3()
        .right_3()
        .rounded_t_xl()
        .border_1()
        .border_b_0()
        .border_color(palette.border)
        // Keep the title and message behind the menu from showing through.
        .bg(Hsla { a: 1., ..cx.theme().background })
        .child(
          v_flex().id("composer-project-matches").test_support().max_h(rems(18.)).overflow_y_scroll().track_scroll(&menu.scroll).p_1().children(rows),
        )
        .child(
          div().absolute().inset_0().child(
            Scrollbar::new(&menu.scroll)
              .id("composer-project-scrollbar")
              .axis(ScrollbarAxis::Vertical)
              .mode(ScrollbarMode::Scrolling)
              .viewport_from_layout(),
          ),
        )
        .into_any_element(),
    )
  }

  /// Starts the conversation that was written.
  pub(super) fn start_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = self.composer.as_ref() else { return };
    // The assistant must not start reading files while a switch is replacing them.
    if let Some(branch) = &self.switching_branch {
      window.push_notification(crate::failure(trf("composerStillSwitching", &[&branch])), cx);
      return;
    }
    let (project, chosen) = (composer.project.clone(), composer.assistant.clone());
    let Some(assistant) = self.enabled_assistants(&project, cx).into_iter().find(|assistant| assistant.id == chosen) else {
      window.push_notification(crate::failure(tr("composerEveryAssistant")), cx);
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
    // What is attached goes as mentions of the files, after the text, as in a conversation.
    let message = self.composer_message(cx);
    // Asked while everything is still in the box, so that declining changes nothing. Conversations that are named are read off
    // the interface thread, and this is run again once their size is known.
    if self.confirmed_large.take().as_deref() != Some(message.as_str()) && !ws_conversation::referenced_ids(&message).is_empty() {
      let lookup = Conversation::new(project.clone(), project.clone(), &assistant.id).lookup();
      let (store, text) = (super::chats::conversations_dir(), message.clone());
      let work = cx.background_executor().spawn(async move { lookup.read(&text, &store).characters() });
      self.measuring = Some(cx.spawn_in(window, async move |this, cx| {
        let size = work.await;
        let _ = this.update_in(cx, |this, window, cx| {
          // Changed meanwhile: what is in the box now was not asked to be sent.
          if this.composer_message(cx) != message {
            return;
          }
          let agreed = message.clone();
          let send = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.confirmed_large = Some(agreed.clone());
            this.start_conversation(window, cx);
          };
          if size > ws_conversation::LARGE_ADDITION {
            this.ask_large_addition(ws_conversation::estimated_tokens(size), send, window, cx);
          } else {
            send(this, window, cx);
          }
        });
      }));
      return;
    }
    let message = crate::chat::with_attachments(message, &self.composer_attachments, &project);
    // A terminal gets the chosen account as a variable in front of the program.
    // The agent's own sign-in, picked while another account is in use, has to set that one aside.
    let prefix = assistant.account.as_ref().map(|commands| match &account {
      Some(account) => format!("{}={} ", commands.variable, quoted(&account.folder().to_string_lossy())),
      None => crate::agent_settings::own_sign_in_prefix(&agents, &assistant.id, &commands.variable),
    });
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
      window.push_notification(crate::failure(tr("composerWriteFirst")), cx);
      return;
    }
    // Done once nothing can hold the message back any more, so that no file is written for a message that stays in the box.
    let message = crate::message_box::file_long_pastes(message, &self.composer_pasted, window, cx);
    let line = || {
      let mut command = assistant.clone();
      command.program = format!("{}{}", prefix.as_deref().unwrap_or_default(), assistant.program);
      command_line(&command, &options.iter().collect::<Vec<_>>(), &message, "")
    };
    let (agent, signed_in) = (assistant.id.clone(), account.as_ref().map(|account| account.id.clone()));
    if let Some(conversation) = conversation {
      // What a conversation is started with is the newest choice, so its follow-ups go there too.
      self.choose_for_app(agent, signed_in, cx);
      // The panel opened while writing goes on beside the conversation.
      if let Some(owner) = self.side_owner(cx) {
        self.move_side(&owner, super::side_panel::SideOwner::Chat(conversation.id.clone()));
      }
      self.clear_composer(window, cx);
      self.begin_chat(conversation, message, window, cx);
      return;
    }
    self.run_conversation(project, line(), window, cx);
  }

  /// The words a new conversation would start with: what is in the box, led by the issue or pull request that was added.
  fn composer_message(&self, cx: &App) -> String {
    let message = crate::pasted::expanded(self.composer_input.read(cx).value().trim_end(), &self.composer_pasted);
    // The added issue or pull request leads, so that the line that names it links the conversation to it.
    match &self.composer_context {
      Some(context) => context.message(&message),
      None => message,
    }
  }

  /// Starts one conversation for each item, in its project, with the assistant and choices a new conversation would offer, and
  /// shows the first. Nothing is started until every project may be: a half started pick would be hard to tell from a whole one.
  pub(super) fn start_each_about(&mut self, items: Vec<(PathBuf, ws_conversation::TaskContext)>, window: &mut Window, cx: &mut Context<Self>) {
    // The assistant must not start reading files while a switch is replacing them.
    if let Some(branch) = &self.switching_branch {
      window.push_notification(crate::failure(trf("composerStillSwitching", &[&branch])), cx);
      return;
    }
    let agents = self.settings.read(cx).preferences.agents.clone();
    if !agents.chat {
      window.push_notification(crate::failure(tr("inboxNeedsChat")), cx);
      return;
    }
    let mut planned = Vec::new();
    for (project, context) in &items {
      let offered = self.enabled_assistants(project, cx);
      // Only an assistant that talks in conversations can run several at once without a terminal for each.
      let mut chatting = offered.iter().filter(|assistant| !assistant.chat.is_empty());
      let preferred = chatting.clone().find(|assistant| assistant.id == agents.default_agent);
      let Some(assistant) = preferred.or_else(|| chatting.next()) else {
        window.push_notification(crate::failure(tr("composerEveryAssistant")), cx);
        return;
      };
      let chosen = agents.provider(&assistant.id);
      let mode = default_mode(assistant, &agents).and_then(|at| assistant.modes.get(at));
      let unrestricted = mode.is_some_and(|mode| mode.unrestricted);
      if let Some(permission) = crate::trust_gate::needed(&self.settings.read(cx).trust, project, project, unrestricted) {
        let items = items.clone();
        // Agreeing comes back here, which asks for the next project that needs it.
        self.ask_permission(permission, move |this, window, cx| this.start_each_about(items.clone(), window, cx), window, cx);
        return;
      }
      let mut conversation = Conversation::new(project.clone(), project.clone(), &assistant.id);
      conversation.model = named(&assistant.models, &chosen.model).and_then(|at| assistant.models.get(at)).map(|choice| choice.name.clone());
      conversation.mode = mode.map(|choice| choice.name.clone());
      conversation.effort = named(&assistant.efforts, &chosen.effort).and_then(|at| assistant.efforts.get(at)).map(|choice| choice.name.clone());
      conversation.account = agents.selected_account(&assistant.id).map(|account| account.id.clone());
      planned.push((conversation, context.message("")));
    }
    let mut first = None;
    for (conversation, message) in planned {
      let chat = self.add_chat(conversation, window, cx);
      chat.update(cx, |chat, cx| chat.send(message, cx));
      self.name_chat(&chat, cx);
      first.get_or_insert(chat);
    }
    let Some(chat) = first else { return };
    if let Some(page) = &self.inbox_page {
      page.update(cx, |page, cx| page.clear_picked(cx));
    }
    self.show_chat(&chat, window, cx);
    // Starting one is a choice of its project, as with a single new conversation.
    let project = chat.read(cx).conversation.project.clone();
    self.open_chat_project(project, window, cx);
    self.check_bases(cx);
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

  /// Puts a file or folder above the message of a new conversation, once, and types its mark where the cursor is.
  pub(super) fn add_composer_attachment(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.composer_attachments.contains(&path) {
      return;
    }
    self.composer_attachments.push(path.clone());
    crate::attachment_view::type_mark(&self.composer_input, &path, self.composer_attachments.len(), window, cx);
    cx.notify();
  }

  /// Takes a waiting attachment of a new conversation away with its mark.
  fn remove_composer_attachment(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(at) = self.composer_attachments.iter().position(|known| known == path) else { return };
    self.composer_attachments.remove(at);
    self.composer_input.update(cx, |input, cx| {
      let text = crate::attachment_marks::removed(&input.value(), at + 1);
      crate::message_box::write(input, text, window, cx);
    });
    cx.notify();
  }

  /// Takes what was dropped on the window of a new conversation: everything waits above the text in the order it came.
  fn drop_on_composer(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
    if self.composer.is_none() {
      return;
    }
    // Pictures and videos wait as copies kept by the app: the dropped files may be temporary ones that are gone by the time the
    // message is read.
    let kept = crate::attachment_view::keep_media(paths.to_vec(), cx);
    cx.spawn_in(window, async move |this, cx| {
      let kept = kept.await;
      let _ = this.update_in(cx, |this, window, cx| {
        for path in kept {
          this.add_composer_attachment(path, window, cx);
        }
      });
    })
    .detach();
  }

  /// Copies the selected words of the box with what their marks name; says whether it did. Without such a mark the field copies
  /// as usual.
  fn copy_from_composer(&mut self, cx: &mut Context<Self>) -> bool {
    let input = self.composer_input.read(cx);
    let value = input.value();
    let words = value.get(input.selected_range());
    let Some(item) = words.and_then(|words| crate::carried::copied(words, &self.composer_attachments, &self.composer_pasted)) else {
      return false;
    };
    cx.write_to_clipboard(item);
    cx.stop_propagation();
    true
  }

  /// Attaches the pictures of a paste to the message of a new conversation once their copies are written.
  fn paste_composer_pictures(&mut self, pictures: crate::paste_image::Pasted, window: &mut Window, cx: &mut Context<Self>) {
    let kept = crate::paste_image::keep(pictures, cx);
    cx.spawn_in(window, async move |this, cx| {
      let kept = kept.await;
      let _ = this.update_in(cx, |this, window, cx| match kept {
        Ok(paths) => {
          for path in paths {
            this.add_composer_attachment(path, window, cx);
          }
          this.keep_draft(cx);
        }
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// Asks for files or a folder and attaches what is chosen to the message of a new conversation.
  fn pick_composer_attachments(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some(tr("commonAttach").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      let _ = this.update_in(cx, |this, window, cx| this.drop_on_composer(&paths, window, cx));
    })
    .detach();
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
    // With none chosen in the box the conversation starts with the level from the settings, so that one is shown.
    let preferred = named(&assistant.efforts, &self.settings.read(cx).preferences.agents.provider(&assistant.id).effort);
    Some(Options {
      model: name(&assistant.models, composer.model),
      effort: name(&assistant.efforts, composer.effort.or(preferred)),
      mode: name(&assistant.modes, composer.mode),
      current: assistant.id,
      efforts: assistant.efforts,
      modes: assistant.modes,
      agents: enabled.into_iter().map(|one| AgentModels { id: one.id, name: one.name, icon: one.icon, models: one.models }).collect(),
      reported: String::new(),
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
  pub(super) fn composer_action(&mut self, action: CardAction, window: &mut Window, cx: &mut Context<Self>) {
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

  /// The permissions of the conversation being written, as a button of the box that opens them.
  pub(super) fn render_permissions(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let options = self.composer_options(composer, cx).filter(|options| !options.modes.is_empty())?;
    Some(permissions_button("composer-permissions", options, Self::composer_actions(cx.entity()), cx))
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
      true => Button::new("composer-project").ghost().small().label(tr("commonChooseAProject")).text_color(muted),
      // A long name is shortened rather than running out of the page.
      false => Button::new("composer-project")
        .ghost()
        .h_auto()
        .px_1()
        .max_w_full()
        .child(div().min_w_0().truncate().text_3xl().font_weight(FontWeight::SEMIBOLD).child(name)),
    };
    let picker = trigger.cursor_pointer().tooltip(tr("composerChangeProject")).native_dropdown_menu({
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
        menu.separator().item(entry(tr("composerOpenFolder"), "icons/folder-input.svg", SetupMode::Import)).item(entry(
          tr("composerCloneFromUrl"),
          "icons/git-fork.svg",
          SetupMode::Clone,
        ))
      }
    });
    let title = |text: &'static str| div().text_3xl().child(text);
    if without_project {
      return v_flex().items_center().gap_2().pb_2().child(title(tr("composerShouldWeWork"))).child(picker).into_any_element();
    }
    v_flex()
      .items_center()
      .gap_2()
      .pb_2()
      // The words and the name wrap onto lines of their own when the page is narrow.
      .w_full()
      .child(
        h_flex()
          .id("composer-question")
          .test_support()
          .w_full()
          .flex_wrap()
          .justify_center()
          .items_center()
          .child(title(tr("composerShouldWeBuild")))
          .child(h_flex().min_w_0().max_w_full().pl_1().child(div().min_w_0().child(picker)).child(title("?"))),
      )
      // A way out for a question that belongs to no project.
      .child(
        Button::new("composer-no-project")
          .ghost()
          .small()
          .cursor_pointer()
          .label(tr("composerOrStartWithout"))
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
      let _ = this.update(cx, |_, cx| {
        cx.set_global(AccountNames(names));
        cx.notify();
      });
    });
  }

  /// The whole window of a new conversation: the question, the message box with the model and its options, and where it starts.
  pub(super) fn render_composer(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(composer) = self.composer.as_ref() else { return div().into_any_element() };
    let workspace = cx.entity();
    let written = !self.composer_input.read(cx).value().trim().is_empty() || !self.composer_attachments.is_empty() || self.composer_context.is_some();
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
    let attaching = workspace.downgrade();
    let add = plus_button(
      "composer-attach",
      move |directories, window, cx| {
        let _ = attaching.update(cx, |this, cx| this.pick_composer_attachments(directories, window, cx));
      },
      cx,
    );
    let left = h_flex().flex_wrap().gap_1p5().items_center().child(add).children(model).children(self.render_permissions(composer, cx));
    // A conversation needs a first message. An assistant that runs in a terminal can be started without one.
    let chats = self.settings.read(cx).preferences.agents.chat
      && self.enabled_assistants(&composer.project, cx).iter().any(|one| one.id == composer.assistant && !one.chat.is_empty());
    let send = crate::message_box::send_button(
      "composer-send",
      written,
      written || !chats,
      tr("composerStartConversation"),
      cx.listener(|this, _, window, cx| this.start_conversation(window, cx)),
      cx,
    );
    // What is attached waits above the text as tiles, each with a cross.
    let attached = (!self.composer_attachments.is_empty()).then(|| {
      let tiles: Vec<_> = self
        .composer_attachments
        .iter()
        .enumerate()
        .map(|(at, path)| {
          let removed = path.clone();
          let remove = cx.listener(move |this, _, window, cx| this.remove_composer_attachment(&removed, window, cx));
          // A click on a picture shows it large and on a video plays it; the other kinds only wait to be sent.
          let kind = crate::attachment_marks::Kind::drawn(path);
          let picture = kind == crate::attachment_marks::Kind::Image;
          let open = (picture || kind == crate::attachment_marks::Kind::Video).then(|| {
            let shown = path.clone();
            Rc::new(cx.listener(move |this, _, window, cx| match picture {
              true => this.show_image(shown.clone(), window, cx),
              false => this.show_video(shown.clone(), window, cx),
            })) as crate::attachment_view::TileAction
          });
          let tile = crate::attachment_view::tile("composer", path, Some(at + 1), Some(Rc::new(remove)), open);
          // Only pictures have the menu; this one already waits in the message, so it is not offered to be added.
          if !picture {
            return tile.into_any_element();
          }
          let (workspace, file) = (cx.weak_entity(), path.clone());
          let run: crate::image_menu::RunImageCommand = Rc::new(move |command, window, cx| {
            let _ = workspace.update(cx, |this, cx| this.run_image_command(command, file.clone(), window, cx));
          });
          let holder = div().id(SharedString::from(format!("composer-attachment-menu-{}", path.display()))).child(tile);
          crate::image_menu::with_image_menu(holder, false, run, cx)
        })
        .collect();
      h_flex().gap_2().flex_wrap().items_center().pb_1().children(tiles).into_any_element()
    });
    let hovering = cx.entity().downgrade();
    let on_mark_hover = move |event: &InlineTokenHoverEvent, _: &mut Window, cx: &mut App| {
      let _ = hovering.update(cx, |this, cx| {
        this.composer_hovered_mark = crate::attachment_view::hovered_after(&this.composer_hovered_mark, event);
        cx.notify();
      });
    };
    let pasting = cx.entity().downgrade();
    let on_paste = move |clipboard: &ClipboardItem, window: &mut Window, cx: &mut App| {
      let folded = pasting.update(cx, |this, cx| {
        // Copied from a message box, with its attachments.
        if let Some(words) = crate::carried::received(clipboard, &mut this.composer_attachments, &mut this.composer_pasted) {
          this.composer_input.update(cx, |input, cx| input.replace(words, window, cx));
          cx.notify();
          return true;
        }
        if let Some(pictures) = crate::paste_image::pictures(clipboard) {
          this.paste_composer_pictures(pictures, window, cx);
          return true;
        }
        crate::message_box::fold_paste(clipboard, &this.composer_input, &mut this.composer_pasted, window, cx)
      });
      folded.unwrap_or(false)
    };
    // The added issue or pull request sits on the top edge of the box, as the answer replied to does in a conversation.
    let context = self.composer_context.as_ref().map(|context| {
      let cancel = Button::new("composer-context-remove").tooltip(tr("commonRemove")).on_click(cx.listener(|this, _, _, cx| {
        this.composer_context = None;
        this.keep_draft(cx);
        cx.notify();
      }));
      let (icon, title) = match context.pull {
        true => ("icons/git-pull-request.svg", tr("inboxPullRequest")),
        false => ("icons/circle-dot.svg", tr("inboxIssue")),
      };
      box_strip(icon, title, &format!("#{} {}", context.number, context.title), None, cancel, true, cx)
    });
    let message = v_flex()
      .relative()
      .w_full()
      .max_w(rems(46.))
      .capture_action(cx.listener(|this, _: &Copy, _, cx| {
        this.copy_from_composer(cx);
      }))
      .capture_action(cx.listener(|this, _: &Cut, window, cx| {
        if this.copy_from_composer(cx) {
          this.composer_input.update(cx, |input, cx| input.replace("", window, cx));
        }
      }))
      // The textarea keeps focus while its project suggestions handle navigation and dismissal.
      .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_composer_project(-1, cx)))
      .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_composer_project(1, cx)))
      .capture_action(cx.listener(|this, _: &Enter, window, cx| {
        if let Some(active) = this.composer.as_ref().and_then(|composer| composer.project_menu.as_ref()).map(|menu| menu.active) {
          this.choose_composer_project(active, window, cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Escape, _, cx| {
        if this.composer.as_mut().and_then(|composer| composer.project_menu.take()).is_some() {
          cx.notify();
          cx.stop_propagation();
        }
      }))
      .children(self.render_composer_projects(composer, cx))
      .children(context)
      .child(message_card_with(attached, &self.composer_input, left, send, on_paste, on_mark_hover, window, cx));
    // Said before the first message, which would start the work from old files.
    let behind = self.base_checks.behind.get(&composer.project).map(|behind| {
      let (folder, base) = (composer.project.clone(), behind.base.clone());
      let update = Button::new("composer-update-base")
        .label(tr("commonUpdate"))
        .on_click(cx.listener(move |this, _, window, cx| this.catch_up(folder.clone(), base.clone(), false, window, cx)));
      div().w_full().max_w(rems(46.)).child(crate::components::repository_notice(crate::components::behind_text(behind), update, cx))
    });
    v_flex()
      .id("composer-view")
      .test_support()
      .size_full()
      .overflow_hidden()
      // What is dropped on the window waits above the text.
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
          .children(behind)
          .child(message)
          .child(self.render_places(composer, cx)),
      )
      .children(crate::attachment_view::hover_card(&self.composer_hovered_mark, &self.composer_input, cx))
      .into_any_element()
  }
}

impl Workspace {
  /// The row over a new conversation that says where it will be: the project and "New thread".
  fn render_composer_path(&self, composer: &Composer, cx: &mut Context<Self>) -> Div {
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
      // Nothing was sent yet, so a new thread is a draft, shown where a conversation shows its status.
      .child(status_mark(ws_conversation::Status::Draft, false, cx))
      .children(self.project_mark(&composer.project, cx))
      .child(div().min_w_0().truncate().text_color(muted).child(project.map_or_else(|| tr("commonNoProject").to_string(), |project| project.name())))
      .child(div().text_color(muted).child("/"))
      .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(tr("commonNewThread")))
      // The project's servers and actions, where a conversation's header has them.
      .child(div().flex_1())
      .child(self.render_actions(gpui_kit::Anchor::TopRight, cx))
  }

  /// The switches of the terminal drawer and the right panel for a new conversation, at the end of the title band.
  pub(super) fn composer_layout_buttons(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let has_shell = self.project_has_drawer_shell(&self.composer.as_ref()?.project);
    Some(
      h_flex()
        .gap_1()
        .items_center()
        .child(terminal_switch(
          layout_switch("composer-terminal-button", "icons/panel-bottom.svg", self.drawer_open, tr("commonToggleTerminal"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_composer_terminal(window, cx))),
          has_shell,
          cx,
        ))
        .child(
          layout_switch("composer-side-button", "icons/panel-right.svg", self.side_open(cx), tr("commonToggleRightPanel"))
            .on_click(cx.listener(|this, _, _, cx| this.set_side_open(!this.side_open(cx), cx))),
        )
        .into_any_element(),
    )
  }

  /// Opens or closes the terminal drawer of a new conversation; opening it starts a shell in the chosen project when there is none.
  pub(super) fn toggle_composer_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(composer) = &self.composer else { return };
    let (open, project) = (!self.drawer_open, composer.project.clone());
    if open && !self.projects.projects.iter().any(|entry| entry.path == project) {
      window.push_notification(Notification::info(tr("composerChooseProject")), cx);
      return;
    }
    if open {
      self.open_chat_project(project, window, cx);
    }
    self.drawer_open = open;
    // An open drawer shows what it has, or offers what it can open; nothing is started by opening it.
    if open {
      self.focus_terminal(window, cx);
    }
    cx.notify();
  }

  /// The window of a new conversation with its terminal drawer under it and its panel at the right, laid out as a conversation's.
  pub(super) fn render_composer_with_panels(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(composer) = self.composer.as_ref() else { return div().into_any_element() };
    let (drawer, side_open) = (self.drawer_open, self.side_open(cx));
    let rem = window.rem_size();
    // The row that names the new conversation runs over the whole width, as a conversation's header does.
    let page = v_flex()
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(self.render_composer_path(composer, cx))
      .child(div().flex_1().min_h_0().w_full().child(self.render_composer(window, cx)))
      .into_any_element();
    let above = if side_open {
      let close = cx.entity();
      let panel = div().relative().size_full().child(self.render_side_panel(cx)).child(
        // As tall as the row of tabs it lies over, so the button is centred in it.
        h_flex()
          .absolute()
          .top_0()
          .right_2()
          .h_10()
          .items_center()
          .child(super::device_pane::side_close_button(move |_, _, cx| close.update(cx, |this, cx| this.set_side_open(false, cx)))),
      );
      // A file chosen in the changes opens at the right of the panel, and a second panel stands before it.
      let file = self.side_file_column(cx);
      if let Some(beside) = self.render_beside(cx) {
        let split = h_resizable("composer-side-beside-split")
          .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(page))
          .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(panel))
          .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(beside));
        let above = match file {
          Some(file) => split.child(resizable_panel().size(rem * 24.).size_range(rem * 18.0..Pixels::MAX).child(file)).into_any_element(),
          None => split.into_any_element(),
        };
        return self.with_terminal_drawer(above, drawer, rem, cx);
      }
      match file {
        Some(file) => h_resizable("composer-side-file-split")
          .child(resizable_panel().size_range(rem * 18.0..Pixels::MAX).child(page))
          .child(resizable_panel().size(rem * 20.).size_range(rem * 14.0..Pixels::MAX).child(panel))
          .child(resizable_panel().size(rem * 30.).size_range(rem * 18.0..Pixels::MAX).child(file))
          .into_any_element(),
        None => h_resizable("composer-side-split")
          .child(resizable_panel().size_range(rem * 22.0..Pixels::MAX).child(page))
          .child(resizable_panel().size(rem * 22.).size_range(rem * 18.0..Pixels::MAX).child(panel))
          .into_any_element(),
      }
    } else {
      page
    };
    self.with_terminal_drawer(above, drawer, rem, cx)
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
