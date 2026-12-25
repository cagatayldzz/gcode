//! The column beside the rail: a search field with the new thread button, and the sessions of every project below it, one row each:
//! the unfinished ones first, then the done ones by day, the latest begun on top. The project and status filters are buttons under the search field.

use super::activity::{Session, Target};
use super::*;
use crate::components::KeyboardStop as _;
use crate::mentions::readable_title;
use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use crate::{activity_state::SessionState, components::avatar_look};
use gpui_kit::component::{
  empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
  menu::PopupMenuItem,
  popover::Popover,
  separator::Separator,
};
use ws_conversation::Status;

impl Workspace {
  /// The column: the header, then the cards in one scrolling list.
  pub(super) fn render_navigator(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let cards = self.render_session_cards(cx);
    // With nothing to list, a note says why and what to do, instead of an empty column.
    let list = if cards.is_empty() { self.render_no_threads(cx) } else { v_flex().gap_1().children(cards).into_any_element() };
    // The handle ties the list to the scrollbar laid over it, which shows how far down a long list is and can be dragged.
    let list = div().id("navigator-sessions").size_full().overflow_y_scroll().track_scroll(&self.navigator_scroll).px_2().pb_2().child(list);
    let rail = crate::theme::surface(colors(cx).rail, cx);
    v_flex()
      .id("navigator")
      // Escape clears picked threads while the list has the keyboard.
      .key_context("ThreadSelection")
      .track_focus(&self.picked.focus)
      // The resizable panel around it gives the width and draws the line beside it.
      .size_full()
      .pt_2()
      .gap_2()
      .bg(rail)
      .child(self.render_navigator_header(cx))
      .child(self.render_threads_toolbar(cx))
      // The shared row fills itself with the content color; this column has the color of the rail.
      .child(crate::components::scrolling_row(list, &self.navigator_scroll, "navigator-scrollbar", cx).bg(rail))
      // Under the list, so that it stays in view however far the sessions are scrolled.
      .children(self.render_tool_update_card(cx))
  }

  /// What the column shows when no thread is listed: the reason (nothing archived, a search or project without a match, no thread yet)
  /// and, where it helps, the button that starts one.
  fn render_no_threads(&self, cx: &mut Context<Self>) -> AnyElement {
    let searching = !self.navigator_query(cx).is_empty();
    let (icon, title, description) = if self.navigator_archived && self.navigator_statuses.is_empty() {
      ("icons/archive.svg", tr("navNoArchivedThreads"), tr("navThreadsArchiveKept"))
    } else if searching {
      ("icons/search.svg", tr("navNoMatchingThreads"), tr("navTryAnotherWordOr"))
    } else if !self.navigator_statuses.is_empty() {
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

<<<<<<< Updated upstream
  /// The row under the search field: the account's limits at the left, the project filter and the new-thread button at the right.
=======
  /// The row under the search field: the project and status filters at the left, the account's limits beside them and the
  /// new-thread button at the right.
>>>>>>> Stashed changes
  fn render_threads_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let new_thread = Button::new("threads-add")
      .ghost()
      .small()
      .icon(Icon::empty().path("icons/square-pen.svg").text_color(muted))
      .tooltip(tr("navNewThreadO"))
      .accessibility_label(tr("commonNewThread"))
      .on_click(cx.listener(|this, _, window, cx| this.new_thread(&crate::NewThread, window, cx)));
<<<<<<< Updated upstream
    let actions = h_flex().flex_none().gap_1().child(self.render_project_filter(true, cx)).child(new_thread);
    // Without an account whose limits can be asked for the room at the left stays empty.
    let usage = self.render_footer_usage(cx);
    h_flex().flex_none().gap_2().px_2().items_center().child(h_flex().flex_1().min_w_0().overflow_hidden().children(usage)).child(actions)
  }

  /// The search field: a row of its own with a line under it, with the filter at its end.
  fn render_navigator_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
      .flex_none()
      .h_10()
      .px_3()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(colors(cx).border)
      .child(Icon::new(IconName::Search).size_3p5().flex_none().text_color(muted))
      .child(div().flex_1().min_w_0().child(Input::new(&self.navigator_search).appearance(false)))
      .child(self.render_session_filter(cx))
=======
    // The two filters stay together at the left edge.
    let filters = h_flex().flex_none().items_center().gap_1().child(self.render_project_filter(true, cx)).child(self.render_status_filter(cx));
    let usage = h_flex().flex_1().min_w_0().justify_center().overflow_hidden().children(self.render_footer_usage(cx));
    h_flex().flex_none().items_center().justify_between().gap_2().px_4().child(filters).child(usage).child(new_thread)
  }

  /// The button beside the project filter: a panel of boxes, one per status, each with how many threads of the list stand in it. Any
  /// number can be ticked, and the panel stays open until a click outside it or Escape. A last box shows the archived conversations
  /// instead of the active ones. The button is tinted while a choice limits the list.
  fn render_status_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
    // Counted over what the archive box, the search and the projects leave, so a number says what choosing that status lists.
    let listed = self.navigator_sessions(cx);
    let counts = Status::ALL.map(|status| (status, listed.iter().filter(|session| session.status == status).count()));
    let chosen = self.navigator_statuses.clone();
    let archived = self.navigator_archived;
    let tint = if chosen.is_empty() && !archived { cx.theme().muted_foreground } else { cx.theme().primary };
    // The names in the order a conversation goes through them, so that the tooltip reads the same however they were chosen.
    let mut names: Vec<&str> = Status::ALL.into_iter().filter(|status| chosen.contains(status)).map(Status::title).collect();
    // The archive is named too, so that the tint is explained while no status is chosen.
    if archived {
      names.push(tr("commonArchived"));
    }
    let tooltip: SharedString = if names.is_empty() { tr("commonStatus").into() } else { trf("navStatus", &[&(names.join(", "))]).into() };
    let workspace = cx.entity();
    let trigger = Button::new("navigator-status-filter")
      .ghost()
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/circle-dashed.svg").text_color(tint))
      .tooltip(tooltip)
      .accessibility_label(tr("commonStatus"));
    // A popover rather than a menu: a menu closes at the first choice. It is built again with every frame, so the ticks follow.
    Popover::new("navigator-status-popover").p_0().rounded_md().trigger(trigger).content(move |_, _, cx| {
      let palette = colors(cx);
      let all = workspace.clone();
      let all_row = super::project_menu::filter_row("status-filter-all", chosen.is_empty(), tr("navAllStatuses"), &palette)
        .child(Label::new(tr("navAllStatuses")).flex_1().min_w_0())
        .on_click(move |_, _, cx| {
          all.update(cx, |this, cx| {
            this.navigator_statuses.clear();
            cx.notify();
          })
        });
      let rows = counts.map(|(status, count)| {
        let workspace = workspace.clone();
        super::project_menu::filter_row(format!("status-filter-{}", status.title()), chosen.contains(&status), status.title(), &palette)
          .child(Label::new(trf("navigatorSessionsCount", &[&status.title(), &count])).flex_1().min_w_0())
          .on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              // A second click on a status takes it out of the choice again.
              if !this.navigator_statuses.remove(&status) {
                this.navigator_statuses.insert(status);
              }
              cx.notify();
            })
          })
      });
      // Apart from the statuses: it changes which conversations they are counted over and chosen from.
      let workspace = workspace.clone();
      let archived_row = super::project_menu::filter_row("status-filter-archived", archived, tr("commonArchived"), &palette)
        .child(Label::new(tr("commonArchived")).flex_1().min_w_0())
        .on_click(move |_, _, cx| {
          workspace.update(cx, |this, cx| {
            this.navigator_archived = !this.navigator_archived;
            cx.notify();
          })
        });
      v_flex()
        .w_56()
        .py_2()
        .child(all_row)
        .child(Separator::horizontal().my_1())
        .children(rows)
        .child(Separator::horizontal().my_1())
        .child(archived_row)
    })
  }

  /// The search field.
  fn render_navigator_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    // The shared soft field, with the magnifier inside it.
    let search = div()
      .flex_1()
      .min_w_0()
      .child(crate::components::soft_input(&self.navigator_search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted)));
    // The search field on a row of its own; the usage of the account is in the footer and on the Usage settings page.
    h_flex().flex_none().px_3().gap_1().items_center().child(search)
>>>>>>> Stashed changes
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
    let toggle = cx.listener(move |this, _, window, cx| {
      this.projects_menu_from_column = compact;
      this.set_projects_menu(!open, window, cx);
    });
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
        .on_click(toggle)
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
        .on_click(toggle)
    };
    // The menu is placed under the button, whose place is measured here.
    div().flex_none().child(button).on_children_prepainted(move |bounds, _, _| {
      if let Some(bounds) = bounds.first() {
        slot.set(*bounds)
      }
    })
  }

  /// The sessions of every project that the search, the project filter and the archive box leave, in no particular order.
  fn navigator_sessions(&self, cx: &App) -> Vec<Session> {
    let wanted = self.navigator_query(cx);
    let mut sessions = self.sessions(cx);
    sessions.retain(|session| {
      let in_project = self.navigator_project_filter.is_empty() || self.navigator_project_filter.iter().any(|project| &session.root == project);
      // The archive box of the status filter: archived or active conversations.
      in_project
        && session.archived == self.navigator_archived
        && (wanted.is_empty() || session.title.to_lowercase().contains(&wanted) || session.project.to_lowercase().contains(&wanted))
    });
    sessions
  }

  /// The sessions the list shows, in its order: those with one of the chosen statuses; pinned ones first, then the unfinished,
  /// then the done ones, each with the latest begun on top.
  pub(super) fn listed_sessions(&self, cx: &App) -> Vec<Session> {
    let mut sessions = self.navigator_sessions(cx);
    // No chosen status limits nothing.
    sessions.retain(|session| self.navigator_statuses.is_empty() || self.navigator_statuses.contains(&session.status));
    // By when a session began, not by its last activity, so that rows do not trade places while their assistants work.
    sessions.sort_by_key(|session| (!session.pinned, session.status.finished(), std::cmp::Reverse(session.started)));
    sessions
  }

  /// The cards of those sessions.
  fn render_session_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let sessions = self.listed_sessions(cx);
    // A heading opens each group, so that the list can be scanned.
    let muted = cx.theme().muted_foreground;
    // The days are those of the user's clock, read once for the whole list.
    let zone = jiff::tz::TimeZone::system();
    let now = jiff::Timestamp::now();
    let mut shown = None;
    let mut cards = Vec::new();
    for session in sessions {
      // Unfinished work stays together however old it is; only finished sessions are parted by the day they began.
      let period = if session.pinned {
        tr("navPinned")
      } else if !session.status.finished() {
        tr("navRecent")
      } else {
        period_of(session.started, now, &zone)
      };
      if shown != Some(period) {
        // A hairline parts two stretches; the rows of one stretch stand by themselves.
        if shown.is_some() {
          cards.push(div().flex_none().h_px().mx_2().bg(colors(cx).border).into_any_element());
        }
        shown = Some(period);
        cards.push(div().px_2().pt_2().text_xs().text_color(muted).child(period).into_any_element());
      }
      cards.push(self.render_session_card(session, cx));
    }
    cards
  }

  /// One session: the mark of its status and its title, over its project, pull request and branch, each with its icon. On hover a
  /// card with the details comes up.
  fn render_session_card(&self, session: Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let hover = crate::theme::raised(palette.hover, cx);
    let project = self.projects.projects.iter().find(|project| project.path == session.root);
    let look = project.map(|project| avatar_look(project, false, cx));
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
    let Session { root, target, project: project_name, title, program, state, status, conflicted, logo, awaits, age, archived, pinned, .. } = session;
    let project_name: SharedString = if project_name.is_empty() { tr("commonNoProject").into() } else { project_name };
    let title: SharedString = readable_title(&title).into();
    // The mark at the start of the card is the conversation's status, with the icons and colors of the status filter, giving way to a
    // the dots of a busy assistant while it works and to a warning while a permission is asked. The dots have the color of the Working
    // status, so that they read as that status. Which assistant runs it is told by the card with the details.
    let mark = match state {
      // Held in the space of the icons it stands in for, so that the title does not move when the work ends.
      SessionState::Working => {
        h_flex().size_4().justify_center().child(crate::components::thinking_dots("session-working", cx.theme().warning)).into_any_element()
      }
      SessionState::NeedsYou => Icon::empty().path("icons/circle-alert.svg").size_4().text_color(cx.theme().warning).into_any_element(),
      SessionState::Done | SessionState::Idle => crate::components::status_icon(status, conflicted, logo.as_deref(), cx).size_4().into_any_element(),
    };
    // Work that ended and was not looked at yet is marked with a blue dot.
    let unread = state == SessionState::Done;
    let unread_tint = cx.theme().blue;
    // The end of the title's line says only what asks for attention: that it was not started yet, that its work was discarded, that
    // it waits for the user, or that its answer is unread. How long ago it did anything is told by the headings and the card with the details.
    let discarded = matches!(&target, Target::Chat(chat) if chat.read(cx).conversation.discarded);
    let (corner, corner_tint): (Option<SharedString>, Hsla) = match status {
      _ if matches!(target, Target::Draft(_)) => (Some(Status::Draft.title().into()), muted),
      _ if discarded => (Some(tr("navDiscarded").into()), muted),
      // The word takes the color of the status, which tells changed code, a pull request and finished work apart. A permission
      // question takes that of the warning at the start of the row, since the status's own is the color of plain text.
      Status::Approval if awaits => (Some(tr("commonReview").into()), cx.theme().warning),
      // A finished terminal waits to be looked at too, but has nothing to review.
      _ if awaits && !(unread && matches!(target, Target::Terminal { .. })) => {
        (Some(tr("commonReview").into()), crate::components::status_look(status, conflicted, cx).1)
      }
      _ if unread => (Some(tr("navUnread").into()), unread_tint),
      _ => (None, muted),
    };
    // The icons of the second line: a folder, or a speech bubble for a conversation without a project.
    let project_icon = if look.is_some() { "icons/folder.svg" } else { "icons/message-square.svg" };
    let small_icon = move |path: &'static str, tint: Hsla| Icon::empty().path(path).size_3p5().flex_none().text_color(tint);
    // A merged pull request is told apart from an open one by its icon and color, and a conflicting one by the color of a warning.
    let pull_request = pull_request.map(|(number, merged)| {
      let (icon, tint) = match (merged, conflicted) {
        (true, _) => ("icons/git-merge.svg", cx.theme().magenta),
        (false, true) => ("icons/git-pull-request.svg", cx.theme().warning),
        (false, false) => ("icons/git-pull-request.svg", cx.theme().success),
      };
      h_flex().flex_none().gap_1().items_center().text_color(tint).child(small_icon(icon, tint)).child(format!("#{number}"))
    });
    // The card with the details, which comes up at the right of the session whichever part of it the pointer is on.
    let detail = {
      let (title, project_name, program, branch, look) = (title.clone(), project_name.clone(), program.clone(), branch.clone(), look);
      let age = SharedString::from(age);
      move |cx: &App| {
        let muted = cx.theme().muted_foreground;
        let line = |icon: AnyElement, text: SharedString| h_flex().gap_2().items_center().child(icon).child(div().min_w_0().child(text));
        let badge = look.clone().map_or_else(
          || Icon::empty().path("icons/folder.svg").size_4().text_color(muted).into_any_element(),
          |look| {
            div()
              .size_4()
              .flex()
              .items_center()
              .justify_center()
              .rounded_md()
              .text_xs()
              .text_color(look.text)
              .when_some(look.fill, |avatar, fill| avatar.bg(fill))
              .child(look.letter)
              .into_any_element()
          },
        );
        v_flex()
          .w_56()
          .p_3()
          .gap_1p5()
          .rounded_md()
          .border_1()
          .border_color(colors(cx).border)
          // Opaque, so that nothing shows through it.
          .bg(colors(cx).background)
          .shadow_md()
          .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
          .child(line(badge, project_name.clone()))
          .children(
            branch.clone().map(|branch| line(Icon::empty().path("icons/git-branch.svg").size_4().text_color(muted).into_any_element(), branch)),
          )
          .child(line(Icon::empty().path("icons/sparkles.svg").size_4().text_color(muted).into_any_element(), program.clone()))
          .child(line(Icon::empty().path("icons/clock.svg").size_4().text_color(muted).into_any_element(), age.clone()))
      }
    };
    let picked = matches!(&target, Target::Chat(chat) if self.picked.chats.contains(chat));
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
    let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let card = h_flex()
      .id(id.clone())
      .test_support()
      .keyboard_row(cx)
      .aria_label(title.clone())
      .relative()
      .group("session-card")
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
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          // The mark and the title first, with what asks for attention after them.
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().size_4().flex().flex_none().items_center().justify_center().child(mark))
              .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(title))
              .when(pinned, |line| line.child(div().id("session-pinned").test_support().flex_none().child(small_icon("icons/pin.svg", muted))))
              // The dot stands before whichever word the line ends with, so that an unread card to review is told apart as well.
              .when(unread, |line| line.child(div().id("session-unread").test_support().flex_none().size_2().rounded_full().bg(unread_tint)))
              .children(corner.map(|corner| div().flex_none().text_xs().text_color(corner_tint).child(corner))),
          )
          // Under it the project and the pull request at the left, and the branch at the right edge.
          .child(
            h_flex()
              .gap_3()
              .items_center()
              .text_xs()
              .text_color(muted)
              // The project's icon stands in a box as wide as the mark above it, so that both lines start their text at one edge.
              .child(
                h_flex()
                  .flex_none()
                  .gap_2()
                  .items_center()
                  .child(div().size_4().flex().flex_none().items_center().justify_center().child(small_icon(project_icon, muted)))
                  .child(div().max_w_24().truncate().child(project_name)),
              )
              .children(pull_request)
              // It takes the room that is left, so that the branch ends at the edge and is what gets cut in a narrow column.
              .child(h_flex().flex_1().min_w_0().gap_1().items_center().justify_end().children(branch.map(|branch| {
                h_flex()
                  .min_w_0()
                  .gap_1()
                  .items_center()
                  .child(small_icon("icons/git-branch.svg", muted))
                  .child(div().min_w_0().truncate().child(branch))
              }))),
          ),
      )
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
      // The details come up at the right of the card, level with its top and a little apart, whichever part of it the pointer is on.
      // The card's place is measured while it is drawn and used at the next frame.
      .child(
        canvas(
          {
            let place = place.clone();
            move |bounds, _, _| place.set(bounds)
          },
          |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .child(
        deferred(
          anchored()
            .position(point(place.get().right() + px(8.), place.get().top()))
            .anchor(Anchor::TopLeft)
            .child(div().invisible().group_hover("session-card", |shown| shown.visible()).child(detail(cx))),
        )
        .with_priority(2),
      )
      .native_context_menu(menu, cx);
    card
  }
}

/// The heading of a done session begun at `started` (seconds since the epoch), by the calendar days of `zone` as seen at `now`.
fn period_of(started: u64, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> &'static str {
  const WEEK: i64 = 7 * 24 * 60 * 60;
  let today = zone.to_datetime(now).date();
  // A time beyond what a moment can hold is simply old.
  let Some(then) = i64::try_from(started).ok().and_then(|second| jiff::Timestamp::from_second(second).ok()) else { return tr("commonOlder") };
  let day = zone.to_datetime(then).date();
  if day == today {
    tr("navigatorSessionsToday")
  } else if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
    tr("navYesterday")
  } else if now.as_second() - then.as_second() < WEEK {
    tr("navLast7Days")
  } else {
    tr("commonOlder")
  }
}
