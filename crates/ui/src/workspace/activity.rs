//! The conversations of every project of the window as the thread column reads them, and the rail button that leads to them.

use super::*;
use crate::activity_state::{age, conversation_title, SessionState};
use crate::components::avatar_look;
use crate::strings::tr;
use ws_conversation::Status;

/// One terminal pane, as the list shows it.
#[derive(Clone)]
pub(super) struct Session {
  pub(super) root: PathBuf,
  pub(super) target: Target,
  pub(super) project: SharedString,
  pub(super) title: SharedString,
  pub(super) state: SessionState,
  pub(super) status: Status,
  /// The id of the assistant of a conversation or draft; empty for a terminal.
  pub(super) assistant: String,
  /// Its pull request conflicts with the base.
  pub(super) conflicted: bool,
  /// Whether the user has to act: to approve changed code, or to answer.
  pub(super) awaits: bool,
  /// Set aside by the user; terminals are never archived.
  pub(super) archived: bool,
  /// Kept at the top by the user; only conversations can be.
  pub(super) pinned: bool,
  pub(super) age: String,
  /// When it began, in seconds since the epoch. The list is ordered by it, so that a row keeps its place while it works.
  pub(super) started: u64,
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
            state,
            // A terminal keeps no record of what it changed, so it is at work or done, and says apart when it wants to be looked at.
            conflicted: false,
            assistant: String::new(),
            status: match state {
              SessionState::Working => Status::Working,
              SessionState::NeedsYou => Status::Approval,
              SessionState::Done | SessionState::Idle => Status::Done,
            },
            awaits: matches!(state, SessionState::NeedsYou | SessionState::Done),
            archived: false,
            pinned: false,
            age: age(terminal.idle_for()),
            started: terminal.opened(),
          });
        }
      }
    }
    for chat in &self.chats {
      let shown = chat.read(cx);
      let conversation = &shown.conversation;
      // Runs of automations are listed here only while in progress, so that finished ones do not crowd out the threads.
      if self.is_filed_run(shown, cx) {
        continue;
      }
      let project = self.projects.projects.iter().find(|entry| entry.path == conversation.project);
      let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
      // Work left in the background keeps a conversation among the working ones, with nothing to review yet.
      let status = shown.shown_status();
      let working = status == Status::Working;
      sessions.push(Session {
        root: conversation.project.clone(),
        target: Target::Chat(chat.clone()),
        project: project.map(Project::name).unwrap_or_default().into(),
        title: conversation.title.clone().into(),
        state: SessionState::of(!conversation.waiting.is_empty(), working, conversation.unseen),
        status,
        assistant: conversation.assistant.clone(),
        conflicted: shown.conflicted && status == Status::PullRequest,
        awaits: !working && conversation.awaits_user(),
        archived: conversation.archived,
        pinned: conversation.pinned,
        age: age(std::time::Duration::from_secs(since.saturating_sub(conversation.updated))),
        started: conversation.started(),
      });
    }
    self.list_drafts(&mut sessions);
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
    // A run held by a question is listed, but the Automations button counts it, so it is left out here.
    let waiting = self
      .sessions(cx)
      .iter()
      .filter(|session| !session.archived && session.awaits)
      .filter(|session| !matches!(&session.target, Target::Chat(chat) if self.is_automation_run(&chat.read(cx).conversation, cx)))
      .count();
    let workspace = cx.entity();
    let button = activity_tab(
      "activity-toggle",
      Icon::empty().path("icons/radar.svg"),
      tr("commonActivity"),
      self.shown_chat.is_some() && !self.shows_automation_run(cx) || self.composer.is_some(),
      &palette,
      move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          // What the button leads to is under Settings, which give way first.
          if this.app_settings.is_some() {
            this.close_settings(window, cx);
          }
          if this.composer.is_none() {
            this.resume_or_start_thread(window, cx);
            return;
          }
          // A second click stays on the window of a new conversation and returns the keyboard to its message box: the button
          // leads to a page, like the others of the rail, and does not toggle it.
          let input = this.composer_input.clone();
          window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
        })
      },
    );
    div().relative().size_9().flex_none().child(button).children((waiting > 0).then(|| activity_corner_count(waiting, cx)))
  }

  /// The project's letter in its color.
  pub(crate) fn project_mark(&self, root: &Path, cx: &App) -> Option<Div> {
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
