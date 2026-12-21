//! The activity list: every conversation with an assistant, in every project of the window, grouped by its status on a board. It takes the main area and is
//! narrowed by a search field and by project and program.

use super::*;
use crate::{
  activity_state::{age, conversation_title, SessionState},
  components::avatar_look,
};
use gpui_kit::component::menu::PopupMenuItem;
use std::time::Duration;
use ws_conversation::Status;

/// How wide the drawer of a conversation is, and how long it takes to slide in.
const DRAWER_WIDTH: Rems = rems(38.);
const DRAWER_SLIDE: Duration = Duration::from_millis(160);

/// The program column when the system does not name the program.
const UNNAMED: &str = "assistant";

/// One terminal pane, as the list shows it.
#[derive(Clone)]
pub(super) struct Session {
  pub(super) root: PathBuf,
  pub(super) target: Target,
  pub(super) project: SharedString,
  pub(super) title: SharedString,
  pub(super) program: SharedString,
  pub(super) state: SessionState,
  pub(super) status: Status,
  /// Set aside by the user; terminals are never archived.
  pub(super) archived: bool,
  pub(super) age: String,
  /// Seconds since the last change, to put the newest first.
  pub(super) idle: u64,
}

/// Where a click on a row goes.
#[derive(Clone)]
pub(super) enum Target {
  Terminal { tab: usize, pane: Entity<Terminal> },
  Chat(Entity<crate::chat::Chat>),
}

/// The icon and the color of a status.
pub(super) fn status_look(status: Status, cx: &App) -> (&'static str, Hsla) {
  let theme = cx.theme();
  match status {
    Status::Draft => ("status/draft.svg", theme.muted_foreground),
    Status::Todo => ("status/todo.svg", theme.success),
    Status::InProgress => ("status/in-progress.svg", theme.warning),
    Status::InReview => ("status/in-review.svg", theme.success),
    Status::Done => ("status/done.svg", theme.primary),
  }
}

/// What being in a status means, told beside its heading.
fn status_meaning(status: Status) -> &'static str {
  match status {
    Status::Draft => "Started, nothing sent yet",
    Status::Todo => "Up next",
    Status::InProgress => "The assistant is at work, or you are",
    Status::InReview => "Answered and waiting for you",
    Status::Done => "Finished",
  }
}

impl Workspace {
  /// Every terminal pane of the window with a conversation, project by project.
  pub(super) fn sessions(&self, cx: &App) -> Vec<Session> {
    let mut sessions = Vec::new();
    for project in &self.projects.projects {
      let Some(tabs) = self.terminal_tabs.get(&project.path) else { continue };
      // A worktree's conversations are listed under the project it belongs to.
      let shown = self.shown_as(&project.path);
      let name = SharedString::from(self.projects.projects.iter().find(|entry| entry.path == shown).map_or_else(|| project.name(), Project::name));
      for (tab, node) in tabs.tabs.iter().enumerate() {
        for pane in node.panes() {
          let terminal = pane.read(cx);
          if !terminal.in_conversation() {
            continue;
          }
          let state = SessionState::of(terminal.needs_attention(), terminal.has_foreground_job(), terminal.is_done());
          sessions.push(Session {
            root: project.path.clone(),
            target: Target::Terminal { tab, pane: pane.clone() },
            project: name.clone(),
            title: conversation_title(&terminal.title()).to_string().into(),
            program: terminal.program().unwrap_or_else(|| UNNAMED.into()),
            state,
            // A terminal keeps no record of its own, so its column follows what it is doing.
            status: match state {
              SessionState::NeedsYou | SessionState::Working => Status::InProgress,
              SessionState::Done => Status::InReview,
              SessionState::Idle => Status::Todo,
            },
            archived: false,
            age: age(terminal.idle_for()),
            idle: terminal.idle_for().as_secs(),
          });
        }
      }
    }
    for chat in &self.chats {
      let shown = chat.read(cx);
      let conversation = &shown.conversation;
      let project = self.projects.projects.iter().find(|entry| entry.path == conversation.project);
      let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
      sessions.push(Session {
        root: conversation.project.clone(),
        target: Target::Chat(chat.clone()),
        project: project.map(Project::name).unwrap_or_default().into(),
        title: conversation.title.clone().into(),
        program: shown.assistant(cx).map_or_else(|| conversation.assistant.clone(), |assistant| assistant.program).into(),
        state: SessionState::of(!conversation.waiting.is_empty(), conversation.working, conversation.unseen),
        status: conversation.board_status(),
        archived: conversation.archived,
        age: age(std::time::Duration::from_secs(since.saturating_sub(conversation.updated))),
        idle: since.saturating_sub(conversation.updated),
      });
    }
    sessions
  }

  /// The rail button, with the number of terminals that ask for the user.
  pub(super) fn render_sessions_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let waiting = self.sessions(cx).iter().filter(|session| !session.archived && session.state == SessionState::NeedsYou).count();
    let workspace = cx.entity();
    let button = activity_tab(
      "activity-toggle",
      Icon::empty().path("icons/radar.svg"),
      "Activity",
      self.activity_open || self.shown_chat.is_some() || self.composer.is_some(),
      &palette,
      move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          let open = !this.activity_open;
          // Also leaves the app's Settings.
          this.leave_settings();
          this.activity_open = open;
          this.focus_handle.focus(window, cx);
          if open {
            this.load_project_status(cx);
          }
          cx.notify();
        })
      },
    );
    div().relative().size_9().flex_none().child(button).children((waiting > 0).then(|| activity_corner_count(waiting, cx)))
  }

  /// The one filter button of the page: a funnel that opens a menu with the projects and the assistants, each chosen or not.
  fn activity_filters(
    &self,
    projects: Vec<(PathBuf, SharedString, usize)>,
    programs: Vec<(SharedString, SharedString, usize)>,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let workspace = cx.entity();
    let (chosen_projects, chosen_programs) = (self.activity_projects.clone(), self.activity_programs.clone());
    let active = !chosen_projects.is_empty() || !chosen_programs.is_empty();
    let tint = if active { cx.theme().primary } else { cx.theme().muted_foreground };
    Button::new("activity-filters")
      .ghost()
      .small()
      // As tall as the search field beside it, with the same rounding, so the two line up.
      .size_8()
      .rounded_lg()
      .icon(Icon::empty().path("icons/list-filter.svg").text_color(tint))
      .tooltip("Filter")
      .accessibility_label("Filter")
      .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
        menu = menu.check_side(gpui_kit::component::Side::Right).item(PopupMenuItem::label("Project"));
        for (root, name, count) in &projects {
          let (workspace, root) = (workspace.clone(), root.clone());
          let checked = chosen_projects.contains(&root);
          menu = menu.item(PopupMenuItem::new(format!("{name}  ({count})")).checked(checked).on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              if !this.activity_projects.remove(&root) {
                this.activity_projects.insert(root.clone());
              }
              cx.notify();
            })
          }));
        }
        if projects.is_empty() {
          menu = menu.item(PopupMenuItem::new("No conversations").disabled(true));
        }
        menu = menu.separator().item(PopupMenuItem::label("Agent"));
        for (program, name, count) in &programs {
          let (workspace, program) = (workspace.clone(), program.clone());
          let checked = chosen_programs.contains(&program);
          menu = menu.item(PopupMenuItem::new(format!("{name}  ({count})")).checked(checked).on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              if !this.activity_programs.remove(&program) {
                this.activity_programs.insert(program.clone());
              }
              cx.notify();
            })
          }));
        }
        menu
      })
  }

  /// The name a row is known by.
  pub(super) fn session_id(target: &Target) -> SharedString {
    match target {
      Target::Terminal { pane, .. } => format!("activity-session-{}", pane.entity_id()),
      Target::Chat(chat) => format!("activity-chat-{}", chat.entity_id()),
    }
    .into()
  }

  /// One conversation as a row across the page: its status, title and what it is doing at the left; its project, assistant, branch,
  /// changed lines and age in columns at the right. A click opens the drawer.
  fn render_session(&self, session: Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let project = self.projects.projects.iter().find(|project| project.path == session.root);
    let look = project.map(|project| avatar_look(project, false, cx));
    let folder = match &session.target {
      Target::Chat(chat) => chat.read(cx).conversation.folder.clone(),
      Target::Terminal { .. } => session.root.clone(),
    };
    let branch = match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&folder) => Some(git.branch.clone()),
      _ => self.project_branches.get(&folder).cloned(),
    };
    let changes = self.worktree_changes.get(&folder).copied().filter(|&(added, removed)| added + removed > 0);
    let id = Self::session_id(&session.target);
    let row_id = SharedString::from(format!("{id}-row"));
    let Session { target, project, title, program, state, status, age, .. } = session;
    let mark = self.status_mark(&target, status, cx);
    // What is happening right now, after the title.
    let (now, tint) = match state {
      SessionState::NeedsYou => ("Asking for you", cx.theme().warning),
      SessionState::Working => ("Working", muted),
      SessionState::Done => ("Turn ended · not seen yet", cx.theme().primary),
      SessionState::Idle if status == Status::Draft => ("No messages yet", muted),
      SessionState::Idle => ("Turn ended", muted),
    };
    let one_line = |text: SharedString| div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text);
    let body = h_flex()
      .id(id.clone())
      .test_support()
      .flex_1()
      .min_w_0()
      .h_full()
      .gap_3()
      .items_center()
      .cursor_pointer()
      // A row has no fill at rest or under the pointer; the whole row is paler at rest (see below) and clears under the pointer.
      .rounded_md()
      // The title keeps a readable width; what it is doing and the columns give way to it in a narrow list.
      .child(
        h_flex()
          .flex_1()
          .min_w_32()
          .overflow_hidden()
          .gap_3()
          .items_center()
          .child(one_line(title).font_weight(FontWeight::MEDIUM))
          .children((state == SessionState::Working).then(|| Spinner::new().xsmall()))
          .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_xs().text_color(tint).child(now)),
      )
      .child(
        h_flex()
          .w_40()
          .min_w_0()
          .overflow_hidden()
          .gap_2()
          .items_center()
          .children(look.map(|look| {
            div()
              .size_4()
              .flex()
              .flex_none()
              .items_center()
              .justify_center()
              .rounded_sm()
              .text_xs()
              .bg(crate::theme::raised(palette.surface_alt, cx))
              .text_color(look.text)
              .when_some(look.fill, |avatar, fill| avatar.bg(fill))
              .child(look.letter)
          }))
          .child(one_line(project)),
      )
      .child(div().w_24().min_w_0().overflow_hidden().text_color(muted).child(one_line(program)))
      .child(h_flex().w_48().min_w_0().overflow_hidden().gap_1p5().items_center().text_xs().text_color(muted).children(branch.map(|branch| {
        h_flex().min_w_0().gap_1p5().child(Icon::empty().path("icons/git-branch.svg").size_3p5().flex_none()).child(one_line(branch.into()))
      })))
      .child(h_flex().w_20().min_w_0().overflow_hidden().gap_1().justify_end().text_xs().children(changes.map(|(added, removed)| {
        h_flex()
          .gap_1()
          .child(Label::new(format!("+{added}")).text_color(cx.theme().success))
          .child(Label::new(format!("−{removed}")).text_color(cx.theme().danger))
      })))
      .child(div().w_8().flex_none().text_right().text_xs().text_color(muted).child(age))
      .on_click(cx.listener(move |this, _, window, cx| this.open_activity_drawer(id.clone(), &target, window, cx)));
    // One row of the status's card: its mark at the left, the columns after it, a faint line above it.
    h_flex()
      .id(row_id)
      .w_full()
      .h_12()
      .flex_none()
      .px_3()
      .gap_2()
      .items_center()
      .border_t_1()
      .border_color(palette.border.opacity(0.5))
      // Slightly faded at rest, in full color while the pointer is on the row.
      .opacity(0.72)
      .hover(|row| row.opacity(1.))
      .child(mark)
      .child(body)
      .into_any_element()
  }

  /// The mark of a card's status. On a conversation it opens the list of statuses; a terminal's only shows where it is.
  fn status_mark(&self, target: &Target, status: Status, cx: &mut Context<Self>) -> AnyElement {
    let (icon, tint) = status_look(status, cx);
    let Target::Chat(chat) = target else {
      // Kept as wide as a conversation's mark (which has a caret) so that the marks of all rows stay on one line.
      return div()
        .w_9()
        .h_6()
        .flex_none()
        .flex()
        .items_center()
        .justify_start()
        .child(div().size_6().flex().items_center().justify_center().child(Icon::empty().path(icon).size_4().text_color(tint)))
        .into_any_element();
    };
    let id = SharedString::from(format!("activity-status-{}", chat.entity_id()));
    h_flex()
      .id(SharedString::from(format!("activity-status-area-{}", chat.entity_id())))
      .w_9()
      .flex_none()
      .items_center()
      // Choosing a status must not also open the drawer.
      .on_click(|_, _, cx| cx.stop_propagation())
      // The caret after the mark tells that it opens the list of statuses.
      .child(Self::status_menu(Button::new(id).ghost().xsmall().size_6(), chat.clone(), status, cx))
      .child(Icon::new(IconName::ChevronDown).size_2p5().text_color(cx.theme().muted_foreground))
      .into_any_element()
  }

  /// Gives a button the mark of a status and the list that changes the conversation's status: shared by the row's mark and the drawer's chip.
  fn status_menu(button: Button, chat: Entity<crate::chat::Chat>, status: Status, cx: &mut Context<Self>) -> impl IntoElement {
    let (icon, tint) = status_look(status, cx);
    let workspace = cx.entity();
    let looks = Status::ALL.map(|status| (status, status_look(status, cx)));
    button.icon(Icon::empty().path(icon).text_color(tint)).tooltip(status.title()).dropdown_menu(move |mut menu, _, _| {
      menu = menu.label("Status");
      for (choice, (icon, tint)) in looks {
        let (chat, workspace) = (chat.clone(), workspace.clone());
        menu = menu.item(
          PopupMenuItem::new(choice.title())
            .icon(Icon::empty().path(icon).text_color(tint))
            .checked(choice == status)
            .on_click(move |_, _, cx| workspace.update(cx, |this, cx| this.set_chat_status(chat.clone(), choice, cx))),
        );
      }
      menu
    })
  }

  /// The row at the top of a conversation's drawer: its status (which can be changed here), its project, its assistant and its branch.
  fn render_drawer_facts(&self, chat: &Entity<crate::chat::Chat>, session: &Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let folder = chat.read(cx).conversation.folder.clone();
    let branch = match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&folder) => Some(git.branch.clone()),
      _ => self.project_branches.get(&folder).cloned(),
    };
    let project = self.projects.projects.iter().find(|project| project.path == session.root);
    let look = project.map(|project| avatar_look(project, false, cx));
    // A fact is a soft pill like the choices under the message box; the project, the assistant and the branch are fixed once the
    // conversation has started, so they are shown and not offered.
    let pill = |id: &'static str| {
      h_flex().id(id).h_8().px_2p5().gap_1p5().items_center().rounded_lg().border_1().border_color(palette.border).bg(palette.hover)
    };
    let status = Self::status_menu(
      Button::new("activity-drawer-status").ghost().small().rounded_lg().label(session.status.title()).dropdown_caret(true),
      chat.clone(),
      session.status,
      cx,
    );
    h_flex()
      .flex_none()
      .flex_wrap()
      .gap_2()
      .px_3()
      .py_2()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .child(status)
      .child(
        pill("activity-drawer-project")
          .children(look.map(|look| {
            div()
              .size_4()
              .flex()
              .items_center()
              .justify_center()
              .rounded_sm()
              .text_xs()
              .text_color(look.text)
              .when_some(look.fill, |avatar, fill| avatar.bg(fill))
              .child(look.letter)
          }))
          .child(Label::new(session.project.clone()).text_color(palette.text)),
      )
      .child(
        pill("activity-drawer-assistant")
          .child(Icon::empty().path("icons/bot.svg").size_4().text_color(palette.text_secondary))
          .child(Label::new(session.program.clone()).text_color(palette.text)),
      )
      .children(branch.map(|branch| {
        pill("activity-drawer-branch")
          .child(Icon::empty().path("icons/git-branch.svg").size_4().text_color(palette.text_secondary))
          .child(Label::new(branch).text_color(palette.text))
      }))
      .into_any_element()
  }

  /// Shows a conversation beside the list and hands it the keyboard.
  fn open_activity_drawer(&mut self, id: SharedString, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
    self.activity_drawer = Some(id);
    match target {
      Target::Terminal { pane, .. } => {
        let pane = pane.clone();
        window.defer(cx, move |window, cx| pane.read(cx).focus_handle(cx).focus(window, cx));
      }
      Target::Chat(chat) => {
        let chat = chat.clone();
        // The drawer has no row of its own over a conversation: its two buttons join the conversation's header.
        let workspace = cx.entity();
        let actions: std::rc::Rc<dyn Fn() -> AnyElement> = {
          let (workspace, chat) = (workspace.clone(), chat.clone());
          std::rc::Rc::new(move || {
            let (open_workspace, open_chat, close_workspace) = (workspace.clone(), chat.clone(), workspace.clone());
            h_flex()
              .gap_1()
              .items_center()
              .child(Button::new("activity-drawer-open").ghost().small().label("Open").tooltip("Open in its project").on_click(
                move |_, window, cx| {
                  open_workspace.update(cx, |this, cx| {
                    this.activity_drawer = None;
                    this.clear_drawer_actions(cx);
                    this.show_chat(&open_chat, window, cx);
                  })
                },
              ))
              .child(
                Button::new("activity-drawer-close")
                  .ghost()
                  .small()
                  .icon(IconName::Close)
                  .tooltip("Close")
                  .on_click(move |_, window, cx| close_workspace.update(cx, |this, cx| this.close_activity_drawer(window, cx))),
              )
              .into_any_element()
          })
        };
        // Read now: it is no longer news.
        chat.update(cx, |chat, cx| {
          chat.conversation.unseen = false;
          chat.drawer_actions = Some(actions);
          cx.notify();
        });
        window.defer(cx, move |window, cx| chat.update(cx, |chat, cx| chat.focus(window, cx)));
      }
    }
    cx.notify();
  }

  /// Takes the drawer's buttons off every conversation, so that none shows them once it is on the main screen.
  pub(super) fn clear_drawer_actions(&mut self, cx: &mut Context<Self>) {
    for chat in &self.chats {
      chat.update(cx, |chat, _| chat.drawer_actions = None);
    }
  }

  /// Puts the drawer away.
  fn close_activity_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.activity_drawer = None;
    self.clear_drawer_actions(cx);
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// The drawer at the right with one conversation, over a shade that closes it. "Open" goes to the conversation's own place.
  fn render_activity_drawer(&self, id: SharedString, session: &Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let (body, target): (AnyElement, Target) = match &session.target {
      Target::Terminal { tab, pane } => (pane.clone().into_any_element(), Target::Terminal { tab: *tab, pane: pane.clone() }),
      Target::Chat(chat) => (chat.clone().into_any_element(), Target::Chat(chat.clone())),
    };
    let root = session.root.clone();
    let panel = v_flex()
      .id("activity-drawer")
      .test_support()
      .absolute()
      .top_0()
      .bottom_0()
      .w(DRAWER_WIDTH)
      .max_w(relative(0.9))
      // Solid even in a see-through window: the list behind must not show through the text.
      .bg(palette.background)
      .border_l_1()
      .border_color(palette.border)
      .shadow_xl()
      .occlude()
      // A conversation carries the drawer's buttons in its own header; the other views get a row for them.
      .children((!matches!(session.target, Target::Chat(_))).then(|| {
        h_flex()
          .flex_none()
          .h_10()
          .px_3()
          .gap_2()
          .items_center()
          .border_b_1()
          .border_color(palette.border)
          .child(Label::new(session.project.clone()).flex_1().min_w_0().text_color(muted).truncate())
          .child(Button::new("activity-drawer-open").ghost().small().label("Open").tooltip("Open in its project").on_click(cx.listener(
            move |this, _, window, cx| {
              this.activity_drawer = None;
              this.clear_drawer_actions(cx);
              match &target {
                Target::Terminal { tab, pane } => this.open_listed_terminal(root.clone(), *tab, pane, window, cx),
                Target::Chat(chat) => this.show_chat(chat, window, cx),
              }
            },
          )))
          .child(
            Button::new("activity-drawer-close")
              .ghost()
              .small()
              .icon(IconName::Close)
              .tooltip("Close")
              .on_click(cx.listener(|this, _, window, cx| this.close_activity_drawer(window, cx))),
          )
      }))
      .children(match &session.target {
        Target::Chat(chat) => Some(self.render_drawer_facts(chat, session, cx)),
        Target::Terminal { .. } => None,
      })
      .child(div().flex_1().min_h_0().child(body))
      // Named after the conversation, so that each one slides in.
      .with_animation(id, Animation::new(DRAWER_SLIDE).with_easing(ease_out_quint()), |panel, progress| {
        panel.right(rems(-DRAWER_WIDTH.0 * (1. - progress)))
      });
    div()
      .absolute()
      .inset_0()
      .child(
        div()
          .id("activity-drawer-shade")
          .absolute()
          .inset_0()
          .occlude()
          .bg(gpui_kit::black().opacity(0.3))
          .on_click(cx.listener(|this, _, window, cx| this.close_activity_drawer(window, cx))),
      )
      .child(panel)
      .into_any_element()
  }

  /// The whole view: the counts and filters on top, then the groups.
  pub(super) fn render_activity(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // Archived conversations stay off the board; the list of threads shows them under its Archived tab.
    let mut sessions = self.sessions(cx);
    sessions.retain(|session| !session.archived);
    let total = sessions.len();
    let waiting = sessions.iter().filter(|session| session.state == SessionState::NeedsYou).count();
    let mut projects: Vec<(PathBuf, SharedString, usize)> = Vec::new();
    let mut programs: Vec<(SharedString, SharedString, usize)> = Vec::new();
    for session in &sessions {
      match projects.iter_mut().find(|(root, ..)| *root == session.root) {
        Some((.., count)) => *count += 1,
        None => projects.push((session.root.clone(), session.project.clone(), 1)),
      }
      match programs.iter_mut().find(|(program, ..)| *program == session.program) {
        Some((.., count)) => *count += 1,
        None => programs.push((session.program.clone(), session.program.clone(), 1)),
      }
    }
    let filters = self.activity_filters(projects, programs, cx);
    let query = self.activity_search.read(cx).value().trim().to_lowercase();
    let shown_all = sessions;
    let mut shown: Vec<&Session> = shown_all
      .iter()
      .filter(|session| self.activity_projects.is_empty() || self.activity_projects.contains(&session.root))
      .filter(|session| self.activity_programs.is_empty() || self.activity_programs.contains(&session.program))
      .filter(|session| [&session.title, &session.project, &session.program].iter().any(|text| text.to_lowercase().contains(&query)))
      .collect();
    // The drawer's conversation is looked up among all of them: a filter hides its card, not the drawer.
    let drawer = self.activity_drawer.clone().and_then(|id| {
      let session = shown_all.iter().find(|session| Self::session_id(&session.target) == id)?;
      Some(self.render_activity_drawer(id, session, cx))
    });
    let mut groups: Vec<AnyElement> = Vec::new();
    // Only the columns that hold a conversation show, so that empty ones do not take room.
    for status in Status::ALL {
      let (rows, rest): (Vec<&Session>, Vec<&Session>) = shown.into_iter().partition(|session| session.status == status);
      shown = rest;
      if rows.is_empty() {
        continue;
      }
      let open = !self.activity_folded.contains(&status);
      let (icon, tint) = status_look(status, cx);
      // One card per status: the heading with the status's icon, then the conversations of that status under it.
      let heading = h_flex()
        .id(SharedString::from(format!("activity-group-{}", status.title())))
        .w_full()
        .h_12()
        .px_3()
        .gap_2()
        .items_center()
        .cursor_pointer()
        // Only the heading is filled; the rows under it show the page.
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .hover(|row| row.bg(crate::theme::raised(palette.hover, cx)))
        .child(div().size_6().flex_none().flex().items_center().justify_center().child(Icon::empty().path(icon).size_4().text_color(tint)))
        .child(Label::new(status.title()).font_weight(FontWeight::SEMIBOLD))
        .child(div().px_1p5().rounded_full().text_xs().bg(crate::theme::raised(palette.hover, cx)).text_color(muted).child(rows.len().to_string()))
        .child(Icon::new(if open && !rows.is_empty() { IconName::ChevronDown } else { IconName::ChevronRight }).size_3().text_color(muted))
        .child(
          div()
            .pl_2()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_xs()
            .text_color(muted)
            .child(status_meaning(status)),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
          if !this.activity_folded.remove(&status) {
            this.activity_folded.insert(status);
          }
          cx.notify();
        }));
      let rows: Vec<AnyElement> = if open { rows.into_iter().map(|session| self.render_session(session.clone(), cx)).collect() } else { Vec::new() };
      groups.push(
        v_flex()
          .w_full()
          .flex_none()
          .rounded_lg()
          .overflow_hidden()
          .border_1()
          .border_color(palette.border)
          .child(heading)
          .children(rows)
          .into_any_element(),
      );
    }
    // Conversations exist but the search or the filters hide every one of them.
    if total > 0 && groups.is_empty() {
      groups.push(
        div()
          .id("activity-no-match")
          .px_4()
          .py_8()
          .text_center()
          .text_color(muted)
          .child(Label::new("No conversation matches the search or the filters."))
          .into_any_element(),
      );
    }
    if total == 0 {
      groups.push(
        div()
          .id("activity-empty")
          .px_4()
          .py_8()
          .text_center()
          .text_color(muted)
          .child(Label::new("No conversations yet. Start one with + on a project, or run an assistant in a terminal."))
          .into_any_element(),
      );
    }
    let summary = format!("{total} {} · {waiting} need you", if total == 1 { "conversation" } else { "conversations" });
    let header = h_flex()
      .flex_none()
      .flex_wrap()
      .min_h_12()
      .py_2()
      .border_b_1()
      .border_color(palette.border)
      .px_4()
      .gap_2()
      .items_center()
      .child(Icon::empty().path("icons/radar.svg").size_4().text_color(muted))
      .child(Label::new("Activity").font_weight(FontWeight::SEMIBOLD))
      // The summary gives way first when the page is narrow.
      .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(muted).child(summary))
      // Kept together: in a narrow page they move under the title as one line, the search field taking what is left.
      .child(
        h_flex()
          .flex_1()
          .min_w_64()
          .max_w_128()
          .gap_1()
          .items_center()
          // One soft filled field with the magnifier inside it, without a line, like the field of the column of threads.
          .child(
            div()
              .flex_1()
              .min_w_0()
              .child(crate::components::soft_input(&self.activity_search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted))),
          )
          .child(filters),
      )
      .into_any_element();
    let header = Some(header);
    v_flex()
      .id("activity-view")
      .relative()
      .overflow_hidden()
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      .children(header)
      // The status cards run the whole width of the page, one under the other.
      .child(
        div().id("activity-groups").flex_1().min_h_0().overflow_y_scroll().child(v_flex().w_full().px_4().pt_3().pb_4().gap_3().children(groups)),
      )
      .children(drawer)
  }
}
