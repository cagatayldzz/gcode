//! The conversations of every project of the window as the Activity views read them, the page's filter, and the drawer one of them
//! opens in. The page itself is in `approvals.rs`.

use super::*;
use crate::activity_state::{age, conversation_title, SessionState};
use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use gpui_kit::component::menu::PopupMenuItem;
use std::time::Duration;
use ws_conversation::Status;

/// How wide the drawer of a conversation is, and how long it takes to slide in.
const DRAWER_WIDTH: Rems = rems(46.);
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
  /// Its pull request conflicts with the base.
  pub(super) conflicted: bool,
  /// Whether the user has to act: to approve changed code, or to answer.
  pub(super) awaits: bool,
  /// Set aside by the user; terminals are never archived.
  pub(super) archived: bool,
  /// Kept at the top by the user; only conversations can be.
  pub(super) pinned: bool,
  pub(super) age: String,
  /// Seconds since the last change, to put the newest first.
  pub(super) idle: u64,
}

/// Where a click on a row goes.
#[derive(Clone)]
pub(super) enum Target {
  Terminal {
    tab: usize,
    pane: Entity<Terminal>,
  },
  Chat(Entity<crate::chat::Chat>),
  /// A conversation that was written but not started, by the id of its draft.
  Draft(String),
}

impl Workspace {
  /// Every terminal pane, saved conversation and draft of this profile's projects, and those that belong to no project.
  pub(super) fn sessions(&self, cx: &App) -> Vec<Session> {
    let mut sessions = Vec::new();
    for project in &self.projects.projects {
      let Some(tabs) = self.terminal_tabs.get(&project.path) else { continue };
      // A worktree's conversations are listed under the project it belongs to.
      let shown = project.path.as_path();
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
            // A terminal keeps no record of what it changed, so it is at work or done, and says apart when it wants to be looked at.
            conflicted: false,
            status: match state {
              SessionState::Working => Status::Working,
              SessionState::NeedsYou => Status::Approval,
              SessionState::Done | SessionState::Idle => Status::Done,
            },
            awaits: matches!(state, SessionState::NeedsYou | SessionState::Done),
            archived: false,
            pinned: false,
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
        conflicted: shown.conflicted && conversation.board_status() == ws_conversation::Status::PullRequest,
        awaits: conversation.awaits_user(),
        archived: conversation.archived,
        pinned: conversation.pinned,
        age: age(std::time::Duration::from_secs(since.saturating_sub(conversation.updated))),
        idle: since.saturating_sub(conversation.updated),
      });
    }
    self.list_drafts(&mut sessions, cx);
    // Conversations and drafts are saved in folders every profile reads, so only the project list tells which are this profile's. The
    // folder of the threads is no project of any list, and its conversations stay.
    let mut own: HashSet<PathBuf> = self.open_projects().map(|project| project.path.clone()).collect();
    own.insert(super::navigator::threads_dir());
    sessions.retain(|session| own.contains(&session.root));
    sessions
  }

  /// The rail button, with the number of conversations that wait for the user.
  pub(super) fn render_sessions_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let waiting = self.sessions(cx).iter().filter(|session| !session.archived && session.awaits).count();
    let workspace = cx.entity();
    let button = activity_tab(
      "activity-toggle",
      Icon::empty().path("icons/radar.svg"),
      tr("Activity"),
      self.activity_open || self.shown_chat.is_some() || self.composer.is_some(),
      &palette,
      move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          if !this.activity_open {
            this.show_activity(window, cx);
            return;
          }
          // A second click puts the page away.
          this.leave_settings();
          this.focus_handle.focus(window, cx);
          cx.notify();
        })
      },
    );
    div().relative().size_9().flex_none().child(button).children((waiting > 0).then(|| activity_corner_count(waiting, cx)))
  }

  /// Puts the Activity page on the main area, in place of whatever is there.
  pub(super) fn show_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Also leaves the app's Settings and the open conversation.
    self.leave_settings();
    self.activity_open = true;
    // The page takes the keyboard, for its queue.
    self.activity_focus.clone().focus(window, cx);
    self.load_project_status(cx);
    cx.notify();
  }

  /// The one filter button of the page: a funnel that opens a menu with the projects and the assistants, each chosen or not.
  pub(super) fn activity_filters(&self, sessions: &[Session], cx: &mut Context<Self>) -> impl IntoElement {
    let mut projects: Vec<(PathBuf, SharedString, usize)> = Vec::new();
    let mut programs: Vec<(SharedString, SharedString, usize)> = Vec::new();
    for session in sessions {
      match projects.iter_mut().find(|(root, ..)| *root == session.root) {
        Some((.., count)) => *count += 1,
        None => projects.push((session.root.clone(), session.project.clone(), 1)),
      }
      match programs.iter_mut().find(|(program, ..)| *program == session.program) {
        Some((.., count)) => *count += 1,
        None => programs.push((session.program.clone(), session.program.clone(), 1)),
      }
    }
    let workspace = cx.entity();
    let (chosen_projects, chosen_programs) = (self.activity_projects.clone(), self.activity_programs.clone());
    let active = !chosen_projects.is_empty() || !chosen_programs.is_empty();
    let tint = if active { cx.theme().primary } else { cx.theme().muted_foreground };
    Button::new("activity-filters")
      .ghost()
      .small()
      // As tall as the search field beside it, with the same rounding, so the two line up.
      .size_8()
      .rounded_md()
      .icon(Icon::empty().path("icons/list-filter.svg").text_color(tint))
      .tooltip(tr("Filter"))
      .accessibility_label(tr("Filter"))
      .native_dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
        menu = menu.check_side(gpui_kit::component::Side::Right).item(PopupMenuItem::label(tr("Project")));
        for (root, name, count) in &projects {
          let (workspace, root) = (workspace.clone(), root.clone());
          let checked = chosen_projects.contains(&root);
          menu = menu.item(PopupMenuItem::new(trf("{name}  ({count})", &[&name, &count])).checked(checked).on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              if !this.activity_projects.remove(&root) {
                this.activity_projects.insert(root.clone());
              }
              cx.notify();
            })
          }));
        }
        if projects.is_empty() {
          menu = menu.item(PopupMenuItem::new(tr("No conversations")).disabled(true));
        }
        menu = menu.separator().item(PopupMenuItem::label(tr("Agent")));
        for (program, name, count) in &programs {
          let (workspace, program) = (workspace.clone(), program.clone());
          let checked = chosen_programs.contains(&program);
          menu = menu.item(PopupMenuItem::new(trf("{name}  ({count})", &[&name, &count])).checked(checked).on_click(move |_, _, cx| {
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
      Target::Draft(id) => format!("activity-draft-{id}"),
    }
    .into()
  }

  /// Shows a conversation beside the list and hands it the keyboard.
  pub(super) fn open_activity_drawer(&mut self, id: SharedString, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
    // A draft has no transcript to show beside the list: it goes on in the window it was written in.
    if let Target::Draft(draft) = target {
      self.open_draft(draft, window, cx);
      return;
    }
    self.activity_drawer = Some(id);
    match target {
      Target::Draft(_) => {}
      Target::Terminal { pane, .. } => {
        let pane = pane.clone();
        window.defer(cx, move |window, cx| pane.read(cx).focus_handle(cx).focus(window, cx));
      }
      Target::Chat(chat) => {
        // Its card lists what its own project has.
        self.sync_card(cx);
        // Its card may still be open from before.
        self.watch_card_changes(chat, cx);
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
              .child(Button::new("activity-drawer-open").ghost().small().label(tr("Open")).tooltip(tr("Open in its project")).on_click(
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
                  .tooltip(tr("Close"))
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
  pub(super) fn close_activity_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.activity_drawer = None;
    self.clear_drawer_actions(cx);
    self.activity_focus.focus(window, cx);
    cx.notify();
  }

  /// The drawer at the right with one conversation, over a shade that closes it. "Open" goes to the conversation's own place.
  pub(super) fn render_activity_drawer(&self, id: SharedString, session: &Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let (body, target): (AnyElement, Target) = match &session.target {
      Target::Terminal { tab, pane } => (pane.clone().into_any_element(), Target::Terminal { tab: *tab, pane: pane.clone() }),
      Target::Chat(chat) => (chat.clone().into_any_element(), Target::Chat(chat.clone())),
      // Never in the drawer: `open_activity_drawer` opens a draft in its own window.
      Target::Draft(id) => (div().into_any_element(), Target::Draft(id.clone())),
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
          .child(Button::new("activity-drawer-open").ghost().small().label(tr("Open")).tooltip(tr("Open in its project")).on_click(cx.listener(
            move |this, _, window, cx| {
              this.activity_drawer = None;
              this.clear_drawer_actions(cx);
              match &target {
                Target::Terminal { tab, pane } => this.open_listed_terminal(root.clone(), *tab, pane, window, cx),
                Target::Chat(chat) => this.show_chat(chat, window, cx),
                Target::Draft(id) => this.open_draft(id, window, cx),
              }
            },
          )))
          .child(
            Button::new("activity-drawer-close")
              .ghost()
              .small()
              .icon(IconName::Close)
              .tooltip(tr("Close"))
              .on_click(cx.listener(|this, _, window, cx| this.close_activity_drawer(window, cx))),
          )
      }))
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
}
