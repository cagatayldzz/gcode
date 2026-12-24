//! The conversations of every project of the window as the thread column reads them, and the rail button that leads to them.

use super::*;
use crate::activity_state::{age, conversation_title, SessionState};
use crate::components::avatar_look;
use crate::strings::tr;
use ws_conversation::Status;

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
  /// The asset path of the logo of what runs in it; `None` draws the plain mark.
  pub(super) icon: Option<String>,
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
            icon: Some("icons/square-terminal.svg".into()),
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
        icon: shown.assistant(cx).and_then(|assistant| assistant.icon),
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
      self.shown_chat.is_some() || self.composer.is_some(),
      &palette,
      move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          // A second click puts the window of a new conversation away.
          if this.composer.is_none() {
            this.show_new_thread(window, cx);
            return;
          }
          this.leave_settings();
          this.focus_handle.focus(window, cx);
          cx.notify();
        })
      },
    );
    div().relative().size_9().flex_none().child(button).children((waiting > 0).then(|| activity_corner_count(waiting, cx)))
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

  /// The project's letter in its color.
  pub(super) fn project_mark(&self, root: &Path, cx: &App) -> Option<Div> {
    let project = self.projects.projects.iter().find(|project| project.path == *root)?;
    let look = avatar_look(project, false, cx);
    Some(
      div()
        .size_4()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_xs()
        .bg(crate::theme::raised(colors(cx).surface_alt, cx))
        .text_color(look.text)
        .when_some(look.fill, |avatar, fill| avatar.bg(fill))
        .child(look.letter),
    )
  }
}
