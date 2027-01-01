//! The column beside the rail: a search field with the new thread button, and the sessions of every project below it, one row each:
//! the running ones first, then the other unfinished ones, then the done ones by day, the latest begun on top. The filter stands at the end of the search field, the project filter under it.

use super::activity::{Session, Target};
use super::thread_groups::ThreadGroup;
use super::*;
use crate::components::KeyboardStop as _;
use crate::components::{scroll_edge_button, scroll_glide_fraction, SCROLL_GLIDE_STEPS};
use crate::mentions::readable_title;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use crate::{activity_state::SessionState, components::avatar_look};
use gpui_kit::component::{
  empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
  menu::PopupMenuItem,
};
use gpui_kit::component::{popover::Popover, spinner::Spinner};
use ws_conversation::Status;

/// How many done threads the list shows at first, and how many more each press of *Show more* adds.
pub(super) const DONE_PAGE: usize = 25;

impl Workspace {
  /// Glides the thread list to the top using the same easing as the conversation scroll control.
  pub(super) fn scroll_threads_to_top(&mut self, _: &crate::ScrollThreadsToTop, _: &mut Window, cx: &mut Context<Self>) {
    self.navigator_glide = Some(cx.spawn(async move |this, cx| {
      for step in 1..=SCROLL_GLIDE_STEPS {
        cx.background_executor().timer(Duration::from_millis(16)).await;
        let kept = this.update(cx, |this, cx| {
          // Read the current offset each frame so changes to the list's height are respected.
          let mut offset = this.navigator_scroll.offset();
          offset.y *= 1. - scroll_glide_fraction(step);
          this.navigator_scroll.set_offset(offset);
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
    }));
  }

  /// The column: the header, then the cards in one scrolling list.
  pub(super) fn render_navigator(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let cards = self.render_session_cards(cx);
    // With nothing to list, a note says why and what to do, instead of an empty column.
    let list = if cards.is_empty() { self.render_no_threads(cx) } else { v_flex().children(cards).into_any_element() };
    let threshold = rems(2.).to_pixels(FONT_SIZE);
    let show_to_top = -self.navigator_scroll.offset().y >= threshold;
    // The handle ties the list to the scrollbar laid over it, which shows how far down a long list is and can be dragged.
    let list = div()
      .id("navigator-sessions")
      .size_full()
      .overflow_y_scroll()
      .track_scroll(&self.navigator_scroll)
      // The user's own scroll takes over from the glide.
      .on_scroll(cx.listener(|this, _, _, _| this.navigator_glide = None))
      .pb_2()
      .child(list);
    let list = crate::components::scrolling_row(list, &self.navigator_scroll, "navigator-scrollbar", cx).when(show_to_top, |list| {
      // Like the conversation control, it floats at the bottom edge of the scrolling area, so that it does not cover the first threads in view.
      let button = scroll_edge_button(
        "navigator-scroll-top",
        "icons/chevron-up.svg",
        tr("viewScrollToTop"),
        cx.listener(|this, _, window, cx| this.scroll_threads_to_top(&crate::ScrollThreadsToTop, window, cx)),
        cx,
      );
      let scroll = self.navigator_scroll.clone();
      list.child(h_flex().absolute().bottom_2().left_0().right_0().justify_center().child(button)).on_children_prepainted(move |_, window, _| {
        // Filtering or resizing can clamp the offset during layout, so check whether the button is still needed.
        if -scroll.offset().y < threshold {
          window.request_animation_frame();
        }
      })
    });
    let rail = crate::theme::surface(colors(cx).rail, cx);
    v_flex()
      .id("navigator")
      // Escape clears picked threads while the list has the keyboard.
      .key_context("ThreadSelection")
      .track_focus(&self.picked.focus)
      // The resizable panel around it gives the width and draws the line beside it.
      .size_full()
      // No padding above the search row, so that the line under it meets the one under the conversation's header.
      .gap_2()
      .bg(rail)
      .child(self.render_navigator_header(cx))
      .child(self.render_threads_toolbar(cx))
      .child(list)
      // Under the list, so that it stays in view however far the sessions are scrolled.
      .children(self.render_tool_update_card(cx))
  }

  /// What the column shows when no thread is listed: the reason (nothing archived, a search or project without a match, no thread yet)
  /// and, where it helps, the button that starts one.
  fn render_no_threads(&self, cx: &mut Context<Self>) -> AnyElement {
    let searching = !self.navigator_query(cx).is_empty();
    let (icon, title, description) = if self.navigator_archived && !self.sessions_narrowed() {
      ("icons/archive.svg", tr("navNoArchivedThreads"), tr("navThreadsArchiveKept"))
    } else if searching {
      ("icons/search.svg", tr("navNoMatchingThreads"), tr("navTryAnotherWordOr"))
    } else if self.sessions_narrowed() {
      ("icons/list-filter.svg", tr("navNoThreadsStatus"), tr("navChooseOtherStatuses"))
    } else if self.navigator_project_filter.contains(&super::navigator::threads_dir()) {
      ("icons/message-square.svg", tr("navNoThreadsWithout"), tr("navStartOneAsk"))
    } else if !self.navigator_project_filter.is_empty() {
      ("icons/message-square.svg", tr("navNoThreadsProject"), tr("navStartOneTalk"))
    } else {
      ("icons/message-square.svg", tr("navNoThreadsYet"), tr("navStartOneTalkAssistant"))
    };
    let start = !self.navigator_archived && !searching;
    Empty::new()
      .w_full()
      .pt_8()
      .header(
        EmptyHeader::new()
          .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path(icon).size_4()))
          .title(EmptyTitle::new().child(title))
          .description(EmptyDescription::new().child(description)),
      )
      .children(start.then(|| {
        Button::new("threads-empty-new")
          .outline()
          .small()
          .icon(Icon::empty().path("icons/square-pen.svg"))
          .label(tr("commonNewThread"))
          .on_click(cx.listener(|this, _, window, cx| this.new_thread(&crate::NewThread, window, cx)))
      }))
      .into_any_element()
  }

  /// The row under the search field: the project filter at the left and the new-thread button at the right.
  fn render_threads_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let new_thread = Button::new("threads-add")
      .ghost()
      .small()
      // Like the project filter at the other end of the row: the same ghost fill and size under the pointer, and a hand cursor.
      .cursor_pointer()
      .icon(Icon::empty().path("icons/square-pen.svg").text_color(muted))
      // The name stands beside the icon, in the icon's color so the two read as one quiet control; the tooltip adds the keys.
      .child(div().text_color(muted).child(tr("commonNewThread")))
      .tooltip(tr("navNewThreadO"))
      .accessibility_label(tr("commonNewThread"))
      .on_click(cx.listener(|this, _, window, cx| this.new_thread(&crate::NewThread, window, cx)));
    // The two buttons sit at opposite ends of the row; the project menu opens rightward from the filter, so it has the room there.
    h_flex().flex_none().gap_1().px_2().items_center().justify_between().child(self.render_project_filter(true, cx)).child(new_thread)
  }

  /// The search field: a row of its own with a line under it, with the filter at its end.
  fn render_navigator_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
    crate::components::search_row(&self.navigator_search, cx).child(self.render_session_filter(cx))
  }

  /// The button that opens the project menu, in two forms: the wide one of the title band (`compact` off), with the chosen projects'
  /// names between a folder and a pair of chevrons, and the funnel beside the new-thread button of the thread column, which shows the
  /// chosen projects' avatars once some are chosen. It is filled while its menu is open.
  pub(super) fn render_project_filter(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let open = self.projects_menu_open && self.projects_menu_from_column == compact;
    let slot = if compact { self.projects_menu_column_bounds.clone() } else { self.projects_menu_bounds.clone() };
    // The projects the cards are limited to, in the order chosen, or "All projects" while none limits them.
    let chosen: Vec<&Project> =
      self.navigator_project_filter.iter().filter_map(|path| self.projects.projects.iter().find(|project| &project.path == path)).collect();
    let without_project = self.navigator_project_filter.contains(&super::navigator::threads_dir());
    let label: SharedString = if without_project {
      tr("commonNoProject").into()
    } else if chosen.is_empty() {
      tr("commonAllProjects").into()
    } else {
      chosen.iter().map(|project| project.name()).collect::<Vec<_>>().join(", ").into()
    };
    // Several projects show as a row of overlapping avatars, so that the filter reads at a glance; one or none as the folder icon.
    let lead = if chosen.len() > 1 {
      h_flex()
        .flex_none()
        .items_center()
        .children(chosen.iter().take(3).enumerate().map(|(at, project)| {
          let look = avatar_look(project, false, cx);
          div()
            .size_5()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(palette.surface_alt)
            .text_xs()
            .bg(crate::theme::raised(palette.hover, cx))
            .text_color(look.text)
            .when_some(look.fill, |avatar, fill| avatar.bg(fill))
            .when(at > 0, |avatar| avatar.ml_neg_1())
            .child(look.letter)
        }))
        .into_any_element()
    } else {
      // One project shows as its own avatar.
      chosen.first().map_or_else(
        || Icon::empty().path("icons/list-filter.svg").into_any_element(),
        |project| {
          let look = avatar_look(project, false, cx);
          div()
            .size_5()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_xs()
            .bg(crate::theme::raised(palette.hover, cx))
            .text_color(look.text)
            .when_some(look.fill, |avatar, fill| avatar.bg(fill))
            .child(look.letter)
            .into_any_element()
        },
      )
    };
    let tooltip: SharedString =
      if without_project || !chosen.is_empty() { trf("navProjectsLabel", &[&label]).into() } else { tr("commonProjects").into() };
    // A funnel while every project is listed; the chosen projects' avatars (or the dashed square of "No project") once some are chosen.
    let lead = match (chosen.len(), without_project) {
      (0, false) => Icon::empty().path("icons/list-filter.svg").text_color(muted).into_any_element(),
      (0, true) => Icon::empty().path("icons/square-dashed.svg").text_color(muted).into_any_element(),
      _ => lead,
    };
    let button = if compact {
      Button::new("navigator-projects-filter")
        .ghost()
        .small()
        .cursor_pointer()
        // Filled like a chosen button of the rail while its menu is open.
        .when(open, |button| button.bg(palette.explorer_selected))
        .child(lead)
        .tooltip(tooltip)
        .accessibility_label(tr("commonProjects"))
    } else {
      // The title band's button names the open project, which the code and Git views show: a folder, the name, a pair of chevrons.
      let lead = Icon::empty().path("icons/folder.svg").size_4().text_color(muted).flex_none().into_any_element();
      let label: SharedString = self
        .projects
        .active
        .as_ref()
        .and_then(|path| self.projects.projects.iter().find(|project| &project.path == path))
        .map_or_else(|| tr("navSelectProject").into(), |project| project.name().into());
      let tooltip: SharedString = trf("navOpenProjectLabel", &[&label]).into();
      Button::new("title-projects-filter")
        .ghost()
        .h_7()
        .min_w_40()
        .max_w_64()
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        // The title band's control gives the fill at rest; this half is filled like a chosen button of the rail while its menu is open.
        .when(open, |button| button.bg(palette.explorer_selected))
        .child(
          h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(lead)
            .child(div().flex_1().min_w_0().truncate().text_left().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(Icon::empty().path("icons/chevrons-up-down.svg").size_4().text_color(muted).flex_none()),
        )
        .tooltip(tooltip)
        .accessibility_label(tr("commonProjects"))
    };
    // The menu hangs from this button in the Kit's popover, which also closes it on a click outside and on Escape. It is opened
    // from commands too, so whether it is open is the window's to say.
    let changed = cx.listener(move |this, open: &bool, window, cx| {
      this.projects_menu_from_column = compact;
      this.set_projects_menu(*open, window, cx);
    });
    let workspace = cx.entity();
    let popover = Popover::new(if compact { "navigator-projects-popover" } else { "title-projects-popover" })
      .appearance(false)
      .open(open)
      .on_open_change(move |open, window, cx| changed(open, window, cx))
      .trigger(button)
      .content(move |_, window, cx| {
        let panel = workspace.update(cx, |this, cx| this.render_projects_panel(window, cx));
        div()
          .id("projects-menu")
          .occlude()
          .mt(super::MENU_GAP)
          .bg(colors(cx).background)
          .border_1()
          .border_color(cx.theme().border)
          .rounded_md()
          .shadow_lg()
          .overflow_hidden()
          .child(panel)
      });
    // The place of the button is measured here: the height of the menu is what is left of the window under it.
    div().flex_none().child(popover).on_children_prepainted(move |bounds, _, _| {
      if let Some(bounds) = bounds.first() {
        slot.set(*bounds)
      }
    })
  }

  /// The sessions of every project that the search, the project filter and the archive box leave, in no particular order.
  fn navigator_sessions(&self, cx: &App) -> Vec<Session> {
    let wanted = self.navigator_query(cx);
    let mut sessions = self.sessions(cx);
    // The texts kept for the search are only needed while there is one.
    if wanted.is_empty() {
      self.thread_search.clear();
    }
    // The calendar is read once for the whole list.
    let (now, zone) = (jiff::Timestamp::now(), jiff::tz::TimeZone::system());
    sessions.retain(|session| {
      let in_project = self.navigator_project_filter.is_empty() || self.navigator_project_filter.iter().any(|project| &session.root == project);
      // The archive box of the filter: archived or active conversations. A terminal has no assistant to be left out by.
      in_project
        && session.archived == self.navigator_archived
        && self.navigator_period.holds(session.started, now, &zone)
        && !self.navigator_hidden_providers.contains(&session.assistant)
        // Last, as it may read through a whole transcript.
        && (wanted.is_empty() || self.thread_mentions(session, &wanted, cx))
    });
    sessions
  }

  /// The sessions the list shows, in its order: those with one of the chosen statuses; pinned ones first, then the unfinished
  /// ones at rest (Recent), then the running ones, then the done ones, each with the latest begun on top.
  pub(super) fn listed_sessions(&self, cx: &App) -> Vec<Session> {
    let mut sessions = self.navigator_sessions(cx);
    // No chosen status limits nothing.
    sessions.retain(|session| self.navigator_statuses.is_empty() || self.navigator_statuses.contains(&session.status.shown()));
    // By when a session began, not by its last activity, so that rows of one group do not trade places while their assistants
    // work: a row only moves when its turn starts or ends. Pinned rows never move for that.
    // The groups follow the headings of the cards: what waits for the user's next step stands above what still runs. Within the
    // pinned group the done ones stay last.
    sessions.sort_by_key(|session| {
      let group = if session.pinned {
        0
      } else if running(session) {
        2
      } else if !session.status.finished() {
        1
      } else {
        3
      };
      (group, session.pinned && session.status.finished(), std::cmp::Reverse(session.started))
    });
    sessions
  }

  /// The listed sessions that have a row, and whether done ones were left out. The done ones pile up, so only the latest begun
  /// have a row until more are asked for; the open conversation keeps its row wherever it stands. A range of picked threads is
  /// taken from these too, so that it never reaches a thread that is out of sight.
  pub(super) fn shown_sessions(&self, cx: &App) -> (Vec<Session>, bool) {
    let mut sessions = self.listed_sessions(cx);
    let all = sessions.len();
    let mut done = 0;
    sessions.retain(|session| {
      // Pinned ones were put where they are by the user, and what still runs or waits is not done.
      if session.pinned || running(session) || !session.status.finished() {
        return true;
      }
      done += 1;
      done <= self.navigator_done_limit || matches!(&session.target, Target::Chat(chat) if self.shown_chat.as_ref() == Some(chat))
    });
    let hidden = sessions.len() < all;
    (sessions, hidden)
  }

  /// The button under the list that gives the next done threads their rows.
  fn render_more_threads(&self, cx: &mut Context<Self>) -> AnyElement {
    let button = Button::new("navigator-show-more")
      .ghost()
      .small()
      .cursor_pointer()
      .label(tr("modelCardShowMore"))
      .text_color(cx.theme().muted_foreground)
      .on_click(cx.listener(|this, _, _, cx| {
        this.navigator_done_limit += DONE_PAGE;
        cx.notify();
      }));
    h_flex().flex_none().w_full().px_2().py_0p5().child(button).into_any_element()
  }

  /// The cards of those sessions, under a heading for each group.
  fn render_session_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    // The days are those of the user's clock, read once for the whole list.
    let zone = jiff::tz::TimeZone::system();
    let now = jiff::Timestamp::now();
    // The list is sorted so that the threads of a group follow each other, so a heading goes wherever the group changes.
    let mut heading = None;
    let mut cards = Vec::new();
    let (sessions, hidden) = self.shown_sessions(cx);
    for session in sessions {
      let group = group_of(&session, now, &zone);
      if heading != Some(group) {
        heading = Some(group);
        cards.push(self.thread_group_row(group, cx));
      }
      // No line parts the cards: the room around them does, and the wrapper keeps the fill of a card inset and rounded.
      let card = self.render_session_card(session, cx);
      cards.push(div().flex_none().w_full().px_2().py_0p5().child(card).into_any_element());
    }
    if hidden {
      cards.push(self.render_more_threads(cx));
    }
    cards
  }

  /// One session on three lines, or on one when the user chose so for its conversation. The three are laid out like an item of
  /// the inbox: the mark of its status and its project's name with the last update, then its title, then its project's letter with
  /// its branch and changed lines and, at the right edge, the chips of its pull request and of the word that asks for attention.
  fn render_session_card(&self, session: Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let hover = crate::theme::raised(palette.hover, cx);
    // A conversation shows the branch of its own work, whatever the folder has checked out; a terminal works on the checked-out one.
    let branch: Option<SharedString> = match (&session.target, &self.git) {
      (Target::Chat(chat), _) => chat.read(cx).conversation.own_branch().map(|name| name.to_owned().into()),
      // A draft gets a branch of its own when it starts, so until then none is shown.
      (Target::Draft(_), _) => None,
      (_, Some(git)) if self.projects.active.as_ref() == Some(&session.root) => Some(git.branch.clone().into()),
      _ => self.project_branches.get(&session.root).cloned().map(Into::into),
    };
    // The pull request of its branch, and whether that was merged already.
    let pull_request = match &session.target {
      Target::Chat(chat) => chat.read(cx).conversation.branch.as_ref().and_then(|branch| Some((branch.pull_request?, branch.merged))),
      Target::Terminal { .. } | Target::Draft(_) => None,
    };
    // The lines its work added and removed and that wait in the folder, as its header counts them.
    let changed_lines = match &session.target {
      Target::Chat(chat) => chat.read(cx).changed_lines,
      Target::Terminal { .. } | Target::Draft(_) => None,
    };
    // Named apart from the rows of the activity list, which the same sessions fill.
    let id = SharedString::from(match &session.target {
      Target::Chat(chat) => format!("nav-session-chat-{}", chat.entity_id()),
      Target::Terminal { pane, .. } => format!("nav-session-pane-{}", pane.entity_id()),
      Target::Draft(id) => format!("nav-session-draft-{id}"),
    });
    let here = match &session.target {
      Target::Chat(chat) => self.shown_chat.as_ref() == Some(chat),
      Target::Terminal { .. } => false,
      Target::Draft(id) => self.composer.as_ref().is_some_and(|composer| composer.draft.as_ref() == Some(id)),
    };
    let Session { root, target, project: project_name, title, state, status, conflicted, awaits, age, archived, pinned, compact, .. } = session;
    let project_name: SharedString = if project_name.is_empty() { tr("commonNoProject").into() } else { project_name };
    let title: SharedString = readable_title(&title).into();
    // The mark at the start of the card is the conversation's status, with the icons and colors of the status filter, giving way to a
    // the dots of a busy assistant while it works and to a warning while a permission is asked. The dots have the color of the Working
    // status, so that they read as that status.
    let mark = match state {
      // Held in the space of the icons it stands in for, so that the line does not shift when the work ends.
      // The space has an id of its own, by which the tests tell that the card counts as working.
      SessionState::Working => h_flex()
        .id("session-working")
        .size_4()
        .justify_center()
        .child(crate::components::thinking_dots("session-working-dots", cx.theme().warning))
        .test_support()
        .into_any_element(),
      SessionState::NeedsYou => Icon::empty().path("icons/circle-alert.svg").size_4().text_color(cx.theme().warning).into_any_element(),
      // A git step on its way turns the same spinner as the Git button of the open conversation, so that the thread tells it
      // from the list too. A busy assistant and a permission question come first.
      SessionState::Done | SessionState::Idle if matches!(&target, Target::Chat(chat) if chat.read(cx).conversation.pushing) => {
        h_flex().id("session-pushing").size_4().justify_center().child(Spinner::new().small()).test_support().into_any_element()
      }
      SessionState::Done | SessionState::Idle => crate::components::status_icon(status, conflicted, cx).size_4().into_any_element(),
    };
    // Work that ended and was not looked at yet is marked with a blue dot.
    let unread = state == SessionState::Done;
    let unread_tint = cx.theme().blue;
    // The word on the third line says what asks for attention: that it was not started yet, that it waits for the user, or that its
    // answer is unread. A done card also says what became of its work, since one mark stands for merged, discarded and set aside.
    let conversation = match &target {
      Target::Chat(chat) => Some(&chat.read(cx).conversation),
      _ => None,
    };
    let discarded = conversation.is_some_and(|conversation| conversation.discarded);
    let done = status == Status::Done;
    // Marking work as done hides it from those to review, so the card keeps saying that it never reached its base.
    let unmerged = done && conversation.is_some_and(|conversation| conversation.unmerged());
    let merged = done
      && conversation
        .is_some_and(|conversation| conversation.delivered.is_some() || conversation.branch.as_ref().is_some_and(|branch| branch.merged));
    let (corner, corner_tint): (Option<SharedString>, Hsla) = match status {
      _ if matches!(target, Target::Draft(_)) => (Some(Status::Draft.title().into()), muted),
      _ if discarded => (Some(tr("navDiscarded").into()), muted),
      _ if unmerged => (Some(tr("navUnmerged").into()), cx.theme().warning),
      // The word takes the color of the status, which tells changed code, a pull request and finished work apart. A permission
      // question takes that of the warning at the start of the card, since the status's own is the color of plain text.
      Status::Approval if awaits => (Some(tr("navWaiting").into()), cx.theme().warning),
      // A finished terminal waits to be looked at too, but has nothing to review.
      _ if awaits && !(unread && matches!(target, Target::Terminal { .. })) => {
        (Some(tr("commonReview").into()), crate::components::status_look(status, conflicted, cx).1)
      }
      _ if unread => (Some(tr("navUnread").into()), unread_tint),
      _ if merged => (Some(tr("viewMerged").into()), muted),
      _ => (None, muted),
    };
    let picked = matches!(&target, Target::Chat(chat) if self.picked.chats.contains(chat));
    // The project is told by its letter beside its name, and a conversation without one by a speech bubble. On a selected card the letter's box gets a line around it, since its fill is too close to the card's own.
    let project_mark = self.project_mark(&root, cx).map_or_else(
      || Icon::empty().path("icons/message-square.svg").size_3p5().text_color(muted).into_any_element(),
      |mark| mark.when(here || picked, |mark| mark.border_1().border_color(colors(cx).control_border)).into_any_element(),
    );
    let small_icon = move |path: &'static str, tint: Hsla| Icon::empty().path(path).size_3p5().flex_none().text_color(tint);
    // A merged pull request is told apart from an open one by its icon and color, and a conflicting one by the color of a warning.
    let pull_request = pull_request.map(|(number, merged)| {
      let (icon, tint) = match (merged, conflicted) {
        (true, _) => ("icons/git-merge.svg", cx.theme().magenta),
        (false, true) => ("icons/git-pull-request.svg", cx.theme().warning),
        (false, false) => ("icons/git-pull-request.svg", cx.theme().success),
      };
      crate::components::chip(format!("#{number}"), Some(small_icon(icon, tint).into_any_element()), cx).text_color(tint)
    });
    // How long ago it last did anything, which the second line shows.
    let age = SharedString::from(age);
    // The name beside the status mark takes the room its line has left, and is cut only where it meets the last update.
    let project_label = div().flex_1().min_w_0().truncate().child(project_name.clone());
    // A command left running in the project's terminals, such as a development server, is told on its threads. A terminal's own
    // card already says so with the mark of its status.
    let terminal_runs = !matches!(target, Target::Terminal { .. }) && self.project_has_terminal_activity(&root, cx);
    let terminal_tint = cx.theme().primary;
    let (open_target, open_root) = (target.clone(), root.clone());
    // A right click: the project's settings, and for a conversation or a draft its deletion.
    let menu = {
      let workspace = cx.entity();
      // What can be copied of a conversation: its id names it to another one, which then reads it.
      let copied = match &target {
        Target::Chat(chat) => {
          let conversation = &chat.read(cx).conversation;
          Some((conversation.id.clone(), conversation.folder.display().to_string()))
        }
        Target::Terminal { .. } | Target::Draft(_) => None,
      };
      let draft = if let Target::Draft(id) = &target { Some(id.clone()) } else { None };
      let copied_branch = branch.clone();
      let (settings_root, chat) = (root.clone(), if let Target::Chat(chat) = &target { Some(chat.clone()) } else { None });
      move |menu: crate::menu::Menu, window: &mut Window, cx: &mut App| {
        let settings = workspace.clone();
        let settings_root = settings_root.clone();
        let project_settings = PopupMenuItem::new(tr("navProjectSettings"))
          .icon(Icon::empty().path("icons/settings.svg"))
          .on_click(move |_, window, cx| settings.update(cx, |this, cx| this.open_project_modal(settings_root.clone(), window, cx)));
        // Nothing of a draft can be pinned, copied or archived yet; it can only be thrown away.
        if let Some(draft) = draft.clone() {
          let workspace = workspace.clone();
          return menu.item(project_settings).separator().item(
            PopupMenuItem::new(tr("navDeleteDraft"))
              .icon(Icon::empty().path("icons/trash.svg"))
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.confirm_remove_draft(draft.clone(), window, cx))),
          );
        }
        let Some(chat) = chat.clone() else { return menu.item(project_settings) };
        // A right click on one of several picked threads is about all of them.
        let several = workspace.read(cx).picked_with(&chat);
        if several.len() > 1 {
          return super::thread_selection::selection_menu(menu, &workspace, chat, several, cx);
        }
        // An archived thread is set aside, so it has no place at the top.
        let menu = if archived {
          menu
        } else {
          let pinning = chat.clone();
          menu.item(
            PopupMenuItem::new(if pinned { tr("navUnpinThread") } else { tr("navPinThread") })
              .icon(Icon::empty().path("icons/pin.svg"))
              .on_click(move |_, _, cx| pinning.update(cx, |chat, cx| chat.set_pinned(!pinned, cx))),
          )
        };
        // Ticked while the row shows one line; choosing it again brings the other lines back.
        let detailing = chat.clone();
        let menu = menu.item(
          PopupMenuItem::new(tr("navThreadDetail"))
            .icon(Icon::empty().path("icons/list.svg"))
            .checked(compact)
            .on_click(move |_, _, cx| detailing.update(cx, |chat, cx| chat.set_compact(!compact, cx))),
        );
        let menu = match copied.clone() {
          Some((id, path)) => {
            let branch = copied_branch.clone();
            menu.submenu_with_icon(Some(Icon::empty().path("icons/copy.svg")), tr("commonCopy"), window, cx, move |menu, _, _| {
              let copy = |label: &'static str, text: String| {
                PopupMenuItem::new(label).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
              };
              menu
                .item(copy(tr("navThreadId"), id.clone()))
                .separator()
                .when_some(branch.clone(), |menu, branch| menu.item(copy(tr("commonBranch"), branch.to_string())))
                .item(copy(tr("navigatorSessionsPath"), path.clone()))
            })
          }
          None => menu,
        };
        // For a conversation started in the wrong project: every other one it could go on in.
        let current = chat.read(cx).conversation.project.clone();
        let others: Vec<(PathBuf, SharedString)> = workspace
          .read(cx)
          .navigator_projects()
          .into_iter()
          .filter(|project| project.path != current)
          .map(|project| (project.path.clone(), project.name().into()))
          .collect();
        let menu = if others.is_empty() {
          menu
        } else {
          let (moving, moved) = (workspace.clone(), chat.clone());
          menu.submenu_with_icon(Some(Icon::empty().path("icons/folder-input.svg")), tr("navMoveToProject"), window, cx, move |mut menu, _, _| {
            for (path, name) in &others {
              let (moving, moved, path) = (moving.clone(), moved.clone(), path.clone());
              menu = menu.item(
                PopupMenuItem::new(name.clone())
                  .on_click(move |_, window, cx| moving.update(cx, |this, cx| this.move_chat_to_project(moved.clone(), path.clone(), window, cx))),
              );
            }
            menu
          })
        };
        // Offered only while it goes by its first message and its assistant can name it. The label says what it costs.
        let menu = if workspace.read(cx).can_name_chat(&chat, cx) {
          let (naming, named) = (workspace.clone(), chat.clone());
          let pending = chat.read(cx).naming.is_some();
          menu.item(
            PopupMenuItem::new(if pending { tr("navNamingThread") } else { tr("navNameThread") })
              .icon(Icon::empty().path("icons/pencil.svg"))
              .disabled(pending)
              .on_click(move |_, window, cx| naming.update(cx, |this, cx| this.name_chat_asked(named.clone(), window, cx))),
          )
        } else {
          menu
        };
        // Only a program that takes tool servers can be given the app's.
        let tooled = cx.has_global::<crate::browser_tools::AppTools>();
        let tools = chat.read(cx).conversation.app_tools.unwrap_or(workspace.read(cx).settings.read(cx).preferences.app_tools);
        let menu = if tooled {
          let toggled = chat.clone();
          menu.item(
            PopupMenuItem::new(tr("navThreadTools"))
              .icon(Icon::empty().path("icons/globe.svg"))
              .checked(tools)
              .on_click(move |_, _, cx| toggled.update(cx, |chat, cx| chat.set_app_tools(!tools, cx))),
          )
        } else {
          menu
        };
        let (archiving, removing, discarding) = (workspace.clone(), workspace.clone(), workspace.clone());
        let has_work = super::discard_work::has_work(chat.read(cx));
        let (archive_chat, discard_chat, remove_chat) = (chat.clone(), chat.clone(), chat);
        menu
          .separator()
          .item(project_settings)
          .separator()
          // Archiving sets the conversation aside without deleting it; an archived one can be brought back.
          .item(
            PopupMenuItem::new(if archived { tr("navUnarchiveConversation") } else { tr("navArchiveConversation") })
              .icon(Icon::empty().path(if archived { "icons/archive-restore.svg" } else { "icons/archive.svg" }))
              .on_click(move |_, window, cx| archiving.update(cx, |this, cx| this.archive_chat(archive_chat.clone(), !archived, window, cx))),
          )
          .when(has_work, |menu| {
            menu.item(
              PopupMenuItem::new(tr("navDiscardWork"))
                .icon(Icon::empty().path("icons/undo-2.svg"))
                .danger()
                .on_click(move |_, window, cx| discarding.update(cx, |this, cx| this.ask_discard(discard_chat.clone(), window, cx))),
            )
          })
          .item(
            PopupMenuItem::new(tr("navDeleteConversation"))
              .icon(Icon::empty().path("icons/trash.svg"))
              .on_click(move |_, window, cx| removing.update(cx, |this, cx| this.confirm_remove_chat(remove_chat.clone(), window, cx))),
          )
      }
    };
    // Both layouts start with the status mark and tell of a pin and the last update in the same way.
    let mark = div().size_4().flex().flex_none().items_center().justify_center().child(mark);
    let pin = pinned.then(|| div().id("session-pinned").test_support().flex_none().child(small_icon("icons/pin.svg", muted)));
    let updated = div().id("session-updated").test_support().flex_none().child(age);
    // On one line there is only the status, the title and, at the right edge, the pin and the last update.
    let content = if compact {
      h_flex()
        .flex_1()
        .min_w_0()
        .gap_1p5()
        .items_center()
        .child(mark)
        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
        .child(h_flex().flex_none().gap_1p5().items_center().text_xs().text_color(muted).children(pin).child(updated))
        .into_any_element()
    } else {
      v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        // Where the thread is and what state it is in; the pin, the last update and the unread dot at the right edge.
        .child(
          h_flex()
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(muted)
            .child(mark)
            .child(project_label)
            // Beside the project, since its terminals are shared by all of its threads.
            .when(terminal_runs, |line| line.child(crate::components::running_terminal_mark(terminal_tint)))
            .children(pin)
            // The times of all cards end near one edge, so that they can be compared down the list.
            .child(updated)
            // The dot closes the line, so that an unread card to review is told apart as well.
            .when(unread, |line| line.child(div().id("session-unread").test_support().flex_none().size_2().rounded_full().bg(unread_tint))),
        )
        // What the thread is about, on a line of its own.
        .child(div().w_full().truncate().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
        // The project's letter and the work of the thread, with its chips at the right edge. The line keeps the height of a
        // chip, so that all cards are equally tall.
        .child(
          h_flex()
            .h_5()
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(muted)
            .child(div().size_4().flex().flex_none().items_center().justify_center().child(project_mark))
            // It takes the room that is left, so that the branch is what gets cut in a narrow column.
            .child(h_flex().flex_1().min_w_0().gap_1().items_center().children(branch.map(|branch| {
              h_flex()
                .min_w_0()
                .gap_1()
                .items_center()
                .child(small_icon("icons/git-branch.svg", muted))
                .child(div().min_w_0().truncate().child(branch))
            })))
            // In the colors of the diff, as on the header's button.
            .children(changed_lines.map(|(added, removed)| {
              h_flex()
                .id("session-changed-lines")
                .test_support()
                .flex_none()
                .gap_1()
                .child(div().text_color(palette.new).child(format!("+{added}")))
                .child(div().text_color(palette.deleted).child(format!("-{removed}")))
            }))
            .children(pull_request)
            .children(corner.map(|corner| crate::components::chip(corner, Some(crate::components::chip_dot(corner_tint)), cx))),
        )
        .into_any_element()
    };
    let card = h_flex()
      .id(id.clone())
      .test_support()
      .keyboard_row(cx)
      .aria_label(title.clone())
      .relative()
      .w_full()
      .px_2()
      .py_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      // No frame: the open conversation is filled, as is the one the pointer is on.
      .when(here, |card| card.bg(hover))
      .hover(|card| card.bg(hover))
      // A picked card is filled and framed, in the theme's quiet border: its accent is near white or black in some themes.
      .when(picked, |card| card.bg(hover).border_1().border_color(colors(cx).control_border))
      .child(content)
      .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| match &open_target {
        Target::Chat(chat) => {
          if !this.pick_thread(chat, event.modifiers(), window, cx) {
            this.show_chat(chat, window, cx);
          }
        }
        Target::Draft(id) => {
          this.picked.clear();
          this.open_draft(id, window, cx);
        }
        Target::Terminal { tab, pane } => this.open_listed_terminal(open_root.clone(), *tab, pane, window, cx),
      }))
      .native_context_menu(menu, cx);
    card.into_any_element()
  }
}

/// Whether the session's turn is still going: its assistant works, or waits for an answer before it can go on.
fn running(session: &Session) -> bool {
  matches!(session.state, SessionState::Working | SessionState::NeedsYou)
}

/// The group a session is listed in. What runs stands apart from what stopped. Unfinished work stays together however old it
/// is; only finished sessions are parted by the day they began.
pub(super) fn group_of(session: &Session, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> ThreadGroup {
  if session.pinned {
    ThreadGroup::Pinned
  } else if running(session) {
    ThreadGroup::Working
  } else if !session.status.finished() {
    ThreadGroup::Recent
  } else {
    period_of(session.started, now, zone)
  }
}

/// The group of a done session begun at `started` (seconds since the epoch), by the calendar days of `zone` as seen at `now`.
fn period_of(started: u64, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> ThreadGroup {
  const WEEK: i64 = 7 * 24 * 60 * 60;
  let today = zone.to_datetime(now).date();
  // A time beyond what a moment can hold is simply old.
  let Some(then) = i64::try_from(started).ok().and_then(|second| jiff::Timestamp::from_second(second).ok()) else { return ThreadGroup::Older };
  let day = zone.to_datetime(then).date();
  if day == today {
    ThreadGroup::Today
  } else if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
    ThreadGroup::Yesterday
  } else if now.as_second() - then.as_second() < WEEK {
    ThreadGroup::LastWeek
  } else {
    ThreadGroup::Older
  }
}
