//! The page of the Activity views: what waits for the user's approval on top, as rows that can be answered and approved in place,
//! and under it the conversations at work, the drafts and the approved ones. The arrows or J and K move through the queue, A
//! approves and Enter opens.

use super::activity::{Session, Target};
use super::*;
use crate::{
  activity_state::SessionState,
  chat::Chat,
  components::{avatar_look, status_look},
  theme::FONT_SIZE_SM,
};
use ws_conversation::Status;

// The page, its queue and the actions on it.
impl Workspace {
  /// The sessions the page lists: not archived, and left by its search field and filters, newest first.
  fn board_sessions(&self, cx: &App) -> Vec<Session> {
    let query = self.activity_search.read(cx).value().trim().to_lowercase();
    let mut sessions = self.sessions(cx);
    sessions.retain(|session| {
      !session.archived
        && (self.activity_projects.is_empty() || self.activity_projects.contains(&session.root))
        && (self.activity_programs.is_empty() || self.activity_programs.contains(&session.program))
        && [&session.title, &session.project, &session.program].iter().any(|text| text.to_lowercase().contains(&query))
    });
    sessions.sort_by_key(|session| session.idle);
    sessions
  }

  /// The sessions that wait for the user, in the order shown.
  fn approval_queue(&self, cx: &App) -> Vec<Session> {
    let mut queue = self.board_sessions(cx);
    queue.retain(|session| session.status.awaits_user());
    queue
  }

  /// The place of the chosen row in the queue: the first one until another is chosen.
  fn selected_at(&self, queue: &[Session]) -> usize {
    let chosen = self.activity_selected.as_ref();
    chosen.and_then(|id| queue.iter().position(|session| &Self::session_id(&session.target) == id)).unwrap_or(0)
  }

  /// Moves the choice through the queue.
  fn move_approval(&mut self, step: isize, cx: &mut Context<Self>) {
    // The keys leave a folded queue alone: nobody sees which row they would act on.
    if self.activity_folded.contains(&Status::Approval) {
      return;
    }
    let queue = self.approval_queue(cx);
    let at = self.selected_at(&queue).saturating_add_signed(step).min(queue.len().saturating_sub(1));
    self.activity_selected = queue.get(at).map(|session| Self::session_id(&session.target));
    cx.notify();
  }

  /// Chooses the next row of the queue.
  pub(super) fn next_approval(&mut self, _: &crate::NextApproval, _: &mut Window, cx: &mut Context<Self>) {
    self.move_approval(1, cx);
  }

  /// Chooses the row before.
  pub(super) fn previous_approval(&mut self, _: &crate::PreviousApproval, _: &mut Window, cx: &mut Context<Self>) {
    self.move_approval(-1, cx);
  }

  /// Approves the chosen row and moves to the one after it.
  pub(super) fn approve_selected(&mut self, _: &crate::ApproveConversation, window: &mut Window, cx: &mut Context<Self>) {
    // The keys leave a folded queue alone: nobody sees which row they would act on.
    if self.activity_folded.contains(&Status::Approval) {
      return;
    }
    let queue = self.approval_queue(cx);
    let at = self.selected_at(&queue);
    let Some(Session { target: Target::Chat(chat), .. }) = queue.get(at) else { return };
    // A question for permission is answered under its row: approving the conversation would not answer it.
    if !chat.read(cx).conversation.waiting.is_empty() {
      return;
    }
    let next = queue.get(at + 1).or_else(|| at.checked_sub(1).and_then(|before| queue.get(before)));
    self.activity_selected = next.map(|session| Self::session_id(&session.target));
    self.approve_chat(chat.clone(), window, cx);
  }

  /// Approves one conversation: work on a branch is merged once the user confirms it, anything else is done.
  fn approve_chat(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    match chat.read(cx).conversation.board_status().approved() {
      Status::Merged => self.ask_to_merge(chat, window, cx),
      status => self.set_chat_status(chat, status, window, cx),
    }
  }

  /// Applies the status chosen in a conversation. Approving the one in the drawer goes on to the next that waits, so that a queue is
  /// worked off without going back to the list.
  pub(super) fn judge_chat(&mut self, chat: Entity<Chat>, status: Status, window: &mut Window, cx: &mut Context<Self>) {
    // These two change the repository, so a dialog asks first and the status follows once Git is done.
    match status {
      Status::Branched => return self.ask_to_branch(chat, window, cx),
      Status::Merged => return self.ask_to_merge(chat, window, cx),
      _ => {}
    }
    let shown = Self::session_id(&Target::Chat(chat.clone()));
    let queue = self.approval_queue(cx);
    self.set_chat_status(chat, status, window, cx);
    if status != Status::Done || self.activity_drawer.as_ref() != Some(&shown) {
      return;
    }
    let at = queue.iter().position(|session| Self::session_id(&session.target) == shown);
    let next = at.and_then(|at| queue.get(at + 1).or_else(|| queue.first()));
    match next.filter(|session| Self::session_id(&session.target) != shown) {
      Some(session) => {
        let id = Self::session_id(&session.target);
        self.clear_drawer_actions(cx);
        self.activity_selected = Some(id.clone());
        self.open_activity_drawer(id, &session.target, window, cx);
      }
      None => self.close_activity_drawer(window, cx),
    }
  }

  /// Puts the drawer away with its key.
  pub(super) fn dismiss_drawer(&mut self, _: &crate::CloseDrawer, window: &mut Window, cx: &mut Context<Self>) {
    if self.activity_drawer.is_some() {
      self.close_activity_drawer(window, cx);
    } else {
      cx.propagate();
    }
  }

  /// Opens the chosen row's conversation beside the list.
  pub(super) fn open_selected_approval(&mut self, _: &crate::OpenApproval, window: &mut Window, cx: &mut Context<Self>) {
    // The keys leave a folded queue alone: nobody sees which row they would act on.
    if self.activity_folded.contains(&Status::Approval) {
      return;
    }
    let queue = self.approval_queue(cx);
    if let Some(session) = queue.get(self.selected_at(&queue)) {
      self.open_activity_drawer(Self::session_id(&session.target), &session.target, window, cx);
    }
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

  /// A question for permission under a row, with its two answers.
  fn render_permission(chat: &Entity<Chat>, request: &ws_conversation::Request, cx: &mut Context<Self>) -> Div {
    let answer = |allowed: bool| {
      let (chat, id) = (chat.clone(), request.id.clone());
      cx.listener(move |_, _: &ClickEvent, _, cx| {
        // The row under the button must not open.
        cx.stop_propagation();
        chat.update(cx, |chat, cx| chat.answer(&id, allowed, cx));
      })
    };
    let (deny, allow) = (answer(false), answer(true));
    h_flex()
      .gap_2()
      .items_center()
      .px_2()
      .py_1p5()
      .rounded_md()
      .bg(cx.theme().warning.opacity(0.1))
      .child(Label::new(format!("Allow {}?", request.tool)).font_weight(FontWeight::SEMIBOLD).flex_none())
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .font_family(cx.theme().mono_font_family.clone())
          .text_size(FONT_SIZE_SM)
          .text_color(cx.theme().muted_foreground)
          .child(request.summary.clone()),
      )
      .child(Button::new(SharedString::from(format!("activity-deny-{}", request.id))).xsmall().ghost().label("Deny").on_click(deny))
      .child(Button::new(SharedString::from(format!("activity-allow-{}", request.id))).xsmall().primary().label("Allow once").on_click(allow))
  }

  /// The line every section shows for a conversation: its status, title, project and age. `extra` stands right after the title, so
  /// that the project and the age keep their columns in all sections.
  fn render_session_line(&self, session: &Session, extra: Vec<AnyElement>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let (icon, tint) = status_look(session.status, cx);
    let lead = match session.status {
      Status::Working => Spinner::new().xsmall().into_any_element(),
      _ => Icon::empty().path(icon).size_4().text_color(tint).into_any_element(),
    };
    h_flex()
      .w_full()
      .h_9()
      .px_3()
      .gap_2()
      .items_center()
      .child(div().size_4().flex().flex_none().items_center().justify_center().child(lead))
      .child(div().flex_1().min_w_0().truncate().child(session.title.clone()))
      .children(extra)
      .children(self.project_mark(&session.root, cx))
      .child(div().flex_none().max_w_40().truncate().text_xs().text_color(muted).child(session.project.clone()))
      .child(div().flex_none().w_8().text_right().text_xs().text_color(muted).child(session.age.clone()))
  }

  /// One row of the queue: the common line with an Approve button, and under it the questions for permission with their answers.
  fn render_waiting_row(&self, session: Session, chosen: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let id = Self::session_id(&session.target);
    let (requests, chat) = match &session.target {
      Target::Chat(chat) => (chat.read(cx).conversation.waiting.clone(), Some(chat.clone())),
      Target::Terminal { .. } => (Vec::new(), None),
    };
    let permissions: Vec<Div> =
      chat.as_ref().map(|chat| requests.iter().map(|request| Self::render_permission(chat, request, cx)).collect()).unwrap_or_default();
    let mut extra: Vec<AnyElement> = Vec::new();
    // An answer nobody has looked at yet.
    if session.state == SessionState::Done {
      extra.push(div().size_2().flex_none().rounded_full().bg(cx.theme().primary).into_any_element());
    }
    // A question for permission is answered under the row: approving the conversation would not answer it.
    if let Some(chat) = chat.filter(|_| requests.is_empty()) {
      let key = SharedString::from(format!("activity-approve-{}", chat.entity_id()));
      // Approving work on a branch merges it, after a dialog that asks.
      let verdict = if session.status == Status::Branched { "Approve and merge" } else { "Approve" };
      let approve = Button::new(key).xsmall().outline().cursor_pointer().icon(IconName::Check).label(verdict);
      extra.push(
        approve
          .on_click(cx.listener(move |this, _, window, cx| {
            // The row under the button must not open.
            cx.stop_propagation();
            this.approve_chat(chat.clone(), window, cx);
          }))
          .into_any_element(),
      );
    }
    let line = self.render_session_line(&session, extra, cx);
    let (clicked, target) = (id.clone(), session.target);
    v_flex()
      .id(id)
      .test_support()
      .w_full()
      .flex_none()
      .rounded_md()
      .cursor_pointer()
      // The row the keys act on.
      .when(chosen, |row| row.bg(crate::theme::raised(palette.hover, cx)))
      .hover(|row| row.bg(crate::theme::raised(palette.hover, cx)))
      .child(line)
      .children((!permissions.is_empty()).then(|| v_flex().px_3().pb_2().gap_2().children(permissions)))
      .on_click(cx.listener(move |this, _, window, cx| {
        this.activity_selected = Some(clicked.clone());
        this.open_activity_drawer(clicked.clone(), &target, window, cx)
      }))
      .into_any_element()
  }

  /// One line of the sections under the queue.
  fn render_quiet_row(&self, session: Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let id = Self::session_id(&session.target);
    let line = self.render_session_line(&session, Vec::new(), cx);
    let (clicked, target) = (id.clone(), session.target);
    line
      .id(id)
      .test_support()
      .flex_none()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(crate::theme::raised(palette.hover, cx)))
      .on_click(cx.listener(move |this, _, window, cx| this.open_activity_drawer(clicked.clone(), &target, window, cx)))
      .into_any_element()
  }

  /// A section of the page as one card: its heading, and its rows unless it is folded.
  fn render_section(&self, status: Status, rows: Vec<AnyElement>, action: Option<Button>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let open = !self.activity_folded.contains(&status);
    // A folded section offers no action: it would act on rows nobody sees.
    let heading = self.render_section_heading(status, rows.len(), action.filter(|_| open), cx);
    v_flex()
      .flex_none()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(crate::theme::raised(palette.surface, cx))
      .child(heading)
      .children(open.then(|| v_flex().p_1().border_t_1().border_color(palette.border).children(rows)))
      .into_any_element()
  }

  /// What stands in the queue's place when nothing waits: a short line that says so, with the way to start something new.
  fn render_caught_up(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    h_flex()
      .id("activity-caught-up")
      .test_support()
      .flex_none()
      .p_3()
      .gap_3()
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Icon::empty().path("icons/circle-check.svg").size_5().flex_none().text_color(cx.theme().success))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(div().font_weight(FontWeight::SEMIBOLD).child("Nothing waits for you."))
          .child(div().text_sm().text_color(muted).child("Answers and changes to review show up here.")),
      )
      .child(
        Button::new("activity-new-thread")
          .small()
          .outline()
          .cursor_pointer()
          .icon(Icon::empty().path("icons/square-pen.svg"))
          .label("New thread")
          .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::NewThread), cx)),
      )
      .into_any_element()
  }

  /// The heading of a section: its name and count, whether it is folded, and at the right what can be done with all its rows.
  fn render_section_heading(&self, status: Status, count: usize, action: Option<Button>, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let open = !self.activity_folded.contains(&status);
    h_flex()
      .id(SharedString::from(format!("activity-group-{}", status.title())))
      .h_9()
      .px_3()
      .gap_2()
      .items_center()
      .cursor_pointer()
      .text_xs()
      .font_weight(FontWeight::SEMIBOLD)
      .text_color(muted)
      .child(status.title())
      .child(count.to_string())
      .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3())
      .child(div().flex_1())
      .children(action)
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.activity_folded.remove(&status) {
          this.activity_folded.insert(status);
        }
        cx.notify();
      }))
      .into_any_element()
  }

  /// Whether a conversation belongs under a choice of the status list; no choice takes them all.
  fn in_status(status: Status, chosen: Option<Status>) -> bool {
    match chosen {
      None => true,
      // Changed code waits for the user like a plain answer.
      Some(Status::Approval) => status.awaits_user(),
      Some(chosen) => status == chosen,
    }
  }

  /// The statuses at the right of the page with how many conversations stand in each; a click shows that one alone.
  fn render_status_list(&self, counts: Vec<(Option<Status>, usize)>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let rows = counts.into_iter().map(|(status, count)| {
      let (icon, tint) = status.map_or(("icons/list.svg", muted), |status| status_look(status, cx));
      let title = status.map_or("All", Status::title);
      let chosen = self.activity_status == status;
      h_flex()
        .id(SharedString::from(format!("activity-status-{title}")))
        .h_8()
        .px_2()
        .gap_2()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .when(chosen, |row| row.bg(palette.hover))
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path(icon).size_4().text_color(tint))
        .child(div().flex_1().min_w_0().truncate().when(chosen, |name| name.font_weight(FontWeight::SEMIBOLD)).child(title))
        .child(div().text_xs().text_color(muted).child(count.to_string()))
        .on_click(cx.listener(move |this, _, _, cx| {
          this.activity_status = status;
          cx.notify();
        }))
    });
    v_flex().flex_none().w_56().p_3().gap_1().border_l_1().border_color(palette.border).children(rows).into_any_element()
  }

  /// The whole page: the header with the search and the filter, the queue, then the other sections.
  pub(super) fn render_activity(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let all: Vec<Session> = self.sessions(cx).into_iter().filter(|session| !session.archived).collect();
    let total = all.len();
    let waiting = all.iter().filter(|session| session.status.awaits_user()).count();
    let filters = self.activity_filters(&all, cx);
    // The drawer's conversation is looked up among all of them: a filter hides its row, not the drawer.
    let drawer = self.activity_drawer.clone().and_then(|id| {
      let session = all.iter().find(|session| Self::session_id(&session.target) == id)?;
      Some(self.render_activity_drawer(id, session, cx))
    });
    let shown = self.board_sessions(cx);
    // The list at the right shows one status alone when one is chosen there.
    let only = self.activity_status;
    let counts: Vec<(Option<Status>, usize)> =
      [None, Some(Status::Approval), Some(Status::Working), Some(Status::Draft), Some(Status::Merged), Some(Status::Done)]
        .into_iter()
        .map(|status| (status, shown.iter().filter(|session| Self::in_status(session.status, status)).count()))
        .collect();
    let shown: Vec<Session> = shown.into_iter().filter(|session| Self::in_status(session.status, only)).collect();
    let of = |status: Status| shown.iter().filter(|session| session.status == status).cloned().collect::<Vec<_>>();
    let note = |id: &'static str, text: &'static str| {
      div().id(id).test_support().px_4().py_8().text_center().text_color(muted).child(Label::new(text)).into_any_element()
    };
    let mut content: Vec<AnyElement> = Vec::new();
    if total == 0 {
      content.push(note("activity-empty", "No conversations yet. Start one with + on a project, or run an assistant in a terminal."));
    } else if shown.is_empty() {
      content.push(note("activity-no-match", "No conversation matches the search or the filters."));
    } else {
      // Changed code and plain answers both wait for the user, so they share the queue.
      let queue: Vec<Session> = shown.iter().filter(|session| session.status.awaits_user()).cloned().collect();
      let chosen = self.selected_at(&queue);
      let approvable: Vec<Entity<Chat>> = queue
        .iter()
        .filter_map(|session| match &session.target {
          // A merge is confirmed one by one, never along with others.
          Target::Chat(chat) if session.status != Status::Branched && chat.read(cx).conversation.waiting.is_empty() => Some(chat.clone()),
          _ => None,
        })
        .collect();
      let waiting_shown = only.is_none() || only == Some(Status::Approval);
      if waiting_shown && queue.is_empty() {
        content.push(self.render_caught_up(cx));
      }
      if !queue.is_empty() {
        let approve_all = (approvable.len() > 1).then(|| {
          let label = format!("Approve all {}", approvable.len());
          Button::new("activity-approve-all").xsmall().outline().cursor_pointer().label(label).on_click(cx.listener(move |this, _, window, cx| {
            // The heading under the button must not fold.
            cx.stop_propagation();
            this.approve_chats(approvable.clone(), window, cx)
          }))
        });
        let rows = queue.into_iter().enumerate().map(|(at, session)| self.render_waiting_row(session, at == chosen, cx)).collect();
        content.push(self.render_section(Status::Approval, rows, approve_all, cx));
      }
      for status in [Status::Working, Status::Draft, Status::Merged, Status::Done] {
        let rows: Vec<AnyElement> = of(status).into_iter().map(|session| self.render_quiet_row(session, cx)).collect();
        if !rows.is_empty() {
          content.push(self.render_section(status, rows, None, cx));
        }
      }
    }
    let summary = format!("{total} {} · {waiting} waiting for you", if total == 1 { "conversation" } else { "conversations" });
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
      .child(Label::new("Activity").font_weight(FontWeight::SEMIBOLD))
      // The summary gives way first when the page is narrow.
      .child(div().flex_1().min_w_0().truncate().text_color(muted).child(summary))
      .child(
        h_flex()
          .flex_1()
          .min_w_64()
          .max_w_96()
          .gap_1()
          .items_center()
          .child(
            div()
              .flex_1()
              .min_w_0()
              .child(crate::components::soft_input(&self.activity_search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted))),
          )
          .child(filters),
      );
    v_flex()
      .id("activity-view")
      .key_context("Activity")
      .track_focus(&self.activity_focus)
      .on_action(cx.listener(Self::next_approval))
      .on_action(cx.listener(Self::previous_approval))
      .on_action(cx.listener(Self::approve_selected))
      .on_action(cx.listener(Self::open_selected_approval))
      .on_action(cx.listener(Self::dismiss_drawer))
      .relative()
      .overflow_hidden()
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(header)
      .child(
        h_flex()
          .flex_1()
          .min_h_0()
          .items_stretch()
          .child(
            div()
              .id("activity-groups")
              .flex_1()
              .min_w_0()
              .min_h_0()
              .overflow_y_scroll()
              // A readable width in the middle of the room left of the status list.
              .child(v_flex().w_full().items_center().child(v_flex().w_full().max_w(rems(56.)).px_4().py_3().gap_2().children(content))),
          )
          .child(self.render_status_list(counts, cx)),
      )
      .children(drawer)
  }
}
