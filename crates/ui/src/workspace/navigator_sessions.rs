//! The column beside the rail: a search field with the new thread button, and the sessions of every project below it, newest first,
//! one card each. The project filter is the button of the title band.

use super::activity::{Session, Target};
use super::*;
use crate::{activity_state::SessionState, components::avatar_look};
use gpui_kit::component::{
  empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
  menu::{PopupMenu, PopupMenuItem},
  tab::{Tab, TabBar},
};

impl Workspace {
  /// The column: the header, then the cards in one scrolling list.
  pub(super) fn render_navigator(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let (cards, working, settled) = self.render_session_cards(cx);
    let (working_count, settled_count) = (working.len(), settled.len());
    // With nothing to list, a note says why and what to do, instead of an empty column.
    let list = if cards.is_empty() && working.is_empty() && settled.is_empty() {
      self.render_no_threads(cx)
    } else {
      v_flex().gap_1().children(cards).into_any_element()
    };
    // The conversations at work and the ones set as done wait in two folding groups at the foot of the column.
    let groups = [("Working", working_count, self.navigator_working_open, working), ("Settled", settled_count, self.navigator_settled_open, settled)]
      .into_iter()
      .filter(|(_, count, _, _)| *count > 0)
      .map(|(title, count, open, rows)| self.render_thread_group(title, count, open, rows, cx))
      .collect::<Vec<_>>();
    v_flex()
      .id("navigator")
      // The resizable panel around it gives the width and draws the line beside it.
      .size_full()
      .pt_2()
      .gap_2()
      .bg(crate::theme::surface(colors(cx).rail, cx))
      .child(self.render_navigator_header(cx))
      .child(self.render_threads_heading(cx))
      .child(div().id("navigator-sessions").flex_1().min_h_0().overflow_y_scroll().px_2().pb_2().child(list))
      .children(self.render_undo_offer(cx))
      .children((!groups.is_empty()).then(|| v_flex().flex_none().max_h(rems(24.)).px_2().pb_2().children(groups)))
      // The project filter and the new-thread button sit at the bottom left, where the menu of the filter opens upward.
      .child(self.render_threads_footer(cx))
  }

  /// One folding group at the foot of the column: its name, how many it holds and a chevron, then its cards while it is open.
  fn render_thread_group(&self, title: &'static str, count: usize, open: bool, rows: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    v_flex()
      .flex_none()
      .child(
        h_flex()
          .id(SharedString::from(format!("threads-group-{title}")))
          .h_8()
          .px_2()
          .gap_2()
          .items_center()
          .text_xs()
          .text_color(muted)
          .cursor_pointer()
          .child(div().flex_1().child(title))
          .child(count.to_string())
          .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3())
          .on_click(cx.listener(move |this, _, _, cx| {
            // Each group folds on its own.
            match title {
              "Working" => this.navigator_working_open = !this.navigator_working_open,
              _ => this.navigator_settled_open = !this.navigator_settled_open,
            }
            cx.notify();
          })),
      )
      .children(open.then(|| {
        div()
          .id(SharedString::from(format!("threads-group-rows-{title}")))
          .max_h(rems(18.))
          .overflow_y_scroll()
          .child(v_flex().gap_1().children(rows))
      }))
      .into_any_element()
  }

  /// What the column shows when no thread is listed: the reason (nothing archived, a search or project without a match, no thread yet)
  /// and, where it helps, the button that starts one.
  fn render_no_threads(&self, cx: &mut Context<Self>) -> AnyElement {
    let searching = !self.navigator_query(cx).is_empty();
    let (icon, title, description) = if self.navigator_archived {
      ("icons/archive.svg", "No archived threads", "Threads you archive are kept here.")
    } else if searching {
      ("icons/search.svg", "No matching threads", "Try another word, or clear the search.")
    } else if self.navigator_project_filter.contains(&super::navigator::threads_dir()) {
      ("icons/message-square.svg", "No threads without a project", "Start one to ask something with no project.")
    } else if !self.navigator_project_filter.is_empty() {
      ("icons/message-square.svg", "No threads in this project", "Start one to talk with an assistant about it.")
    } else {
      ("icons/message-square.svg", "No threads yet", "Start one to talk with an assistant.")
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
          .label("New thread")
          .on_click(cx.listener(|this, _, window, cx| this.new_thread(&crate::NewThread, window, cx)))
      }))
      .into_any_element()
  }

  /// The heading of the list of threads: the tabs, and under them the project filter and the button that starts a new thread.
  fn render_threads_heading(&self, cx: &mut Context<Self>) -> impl IntoElement {
    // Only the tabs: the project filter and the new-thread button are at the foot of the column.
    v_flex()
      .flex_none()
      .gap_1()
      .px_3()
      // The same segmented control as the Git panel's: the active conversations or the archived ones.
      .child(
        h_flex().items_center().child(
          TabBar::new("threads-archive-switch")
            .segmented()
            .xsmall()
            .flex_none()
            .bg(crate::theme::raised(colors(cx).surface_alt, cx))
            .selected_index(usize::from(self.navigator_archived))
            .on_click(cx.listener(|this, index: &usize, _, cx| {
              this.navigator_archived = *index == 1;
              cx.notify();
            }))
            .children([Tab::new().cursor_pointer().label("Threads"), Tab::new().cursor_pointer().label("Archived")]),
        ),
      )
  }

  /// The foot of the thread column: the project filter and the new-thread button, side by side at the left.
  fn render_threads_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex().flex_none().items_center().gap_1().px_3().pb_3().child(self.render_project_filter(true, cx)).child(
      Button::new("threads-add")
        .ghost()
        .small()
        .icon(Icon::empty().path("icons/square-pen.svg").text_color(muted))
        .tooltip("New thread (⇧⌘O)")
        .accessibility_label("New thread")
        .on_click(cx.listener(|this, _, window, cx| this.new_thread(&crate::NewThread, window, cx))),
    )
  }

  /// The search field, with the project filter under it.
  fn render_navigator_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    // The shared soft field, with the magnifier inside it.
    let search = div()
      .flex_1()
      .min_w_0()
      .child(crate::components::soft_input(&self.navigator_search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted)));
    // The search row, and under it the project the cards are limited to.
    v_flex().flex_none().gap_2().child(h_flex().flex_none().px_2().gap_1().items_center().child(search))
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
      "No project".into()
    } else if chosen.is_empty() {
      "All projects".into()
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
            .rounded_sm()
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
            .rounded_sm()
            .text_xs()
            .bg(crate::theme::raised(palette.hover, cx))
            .text_color(look.text)
            .when_some(look.fill, |avatar, fill| avatar.bg(fill))
            .child(look.letter)
            .into_any_element()
        },
      )
    };
    let tooltip: SharedString = if without_project || !chosen.is_empty() { format!("Projects: {label}").into() } else { "Projects".into() };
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
        .accessibility_label("Projects")
        .on_click(toggle)
    } else {
      // The title band's button names the open project, which the code and Git views show: a folder, the name, a pair of chevrons.
      let lead = Icon::empty().path("icons/folder.svg").size_4().text_color(muted).flex_none().into_any_element();
      let label: SharedString = self
        .projects
        .active
        .as_ref()
        .and_then(|path| self.projects.projects.iter().find(|project| &project.path == path))
        .map_or_else(|| "Select a project".into(), |project| project.name().into());
      let tooltip: SharedString = format!("Open project: {label}").into();
      Button::new("title-projects-filter")
        .ghost()
        .h_7()
        .min_w_40()
        .max_w_64()
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        // Raised at rest; filled like a chosen button of the rail while its menu is open.
        .bg(crate::theme::raised(palette.surface_alt, cx))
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
        .accessibility_label("Projects")
        .on_click(toggle)
    };
    // The menu is placed under the button, whose place is measured here.
    div().flex_none().child(button).on_children_prepainted(move |bounds, _, _| {
      if let Some(bounds) = bounds.first() {
        slot.set(*bounds)
      }
    })
  }

  /// The sessions of every project that the search and the project filter leave, newest first.
  /// The cards of the column in three lots: the ones listed on top, then the ones whose assistant works and the ones set as done, which
  /// have a group of their own. The archive lists everything in one.
  fn render_session_cards(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>, Vec<AnyElement>) {
    let wanted = self.navigator_query(cx);
    let mut sessions = self.sessions(cx);
    sessions.retain(|session| {
      let in_project = self.navigator_project_filter.is_empty()
        || self.navigator_project_filter.iter().any(|project| self.shown_as(&session.root) == project.as_path());
      // The tab chosen above the list: archived or active conversations.
      in_project
        && session.archived == self.navigator_archived
        && (wanted.is_empty() || session.title.to_lowercase().contains(&wanted) || session.project.to_lowercase().contains(&wanted))
    });
    sessions.sort_by_key(|session| session.idle);
    let (mut top, mut working, mut settled) = (Vec::new(), Vec::new(), Vec::new());
    for session in sessions {
      let lot = match (self.navigator_archived, session.state, session.status) {
        (true, ..) => &mut top,
        (false, SessionState::Working, _) => &mut working,
        (false, _, ws_conversation::Status::Done) => &mut settled,
        _ => &mut top,
      };
      let card = self.render_session_card(session, cx);
      lot.push(card);
    }
    (top, working, settled)
  }

  /// One session: its project and age, its title, and where it runs with the mark of what it is doing. On hover a card with the details comes up.
  fn render_session_card(&self, session: Session, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let hover = crate::theme::raised(palette.hover, cx);
    let project = self.projects.projects.iter().find(|project| project.path == self.shown_as(&session.root));
    let look = project.map(|project| avatar_look(project, false, cx));
    let folder = match &session.target {
      Target::Chat(chat) => chat.read(cx).conversation.folder.clone(),
      Target::Terminal { .. } => session.root.clone(),
    };
    let branch: Option<SharedString> = match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&folder) => Some(git.branch.clone().into()),
      _ => self.project_branches.get(&folder).cloned().map(Into::into),
    };
    // Named apart from the rows of the activity list, which the same sessions fill.
    let id = SharedString::from(match &session.target {
      Target::Chat(chat) => format!("nav-session-chat-{}", chat.entity_id()),
      Target::Terminal { pane, .. } => format!("nav-session-pane-{}", pane.entity_id()),
    });
    let here = match &session.target {
      Target::Chat(chat) => self.shown_chat.as_ref() == Some(chat),
      Target::Terminal { .. } => false,
    };
    let Session { root, target, project: project_name, title, program, state, age, archived, .. } = session;
    let project_name: SharedString = if project_name.is_empty() { "No project".into() } else { project_name };
    // What the assistant is doing: at work, asking for the user, or the mark of the program.
    // A finished or resting session has no mark: the program's star says nothing the card does not already.
    let mark = match state {
      SessionState::Working => Some(Spinner::new().xsmall().into_any_element()),
      SessionState::NeedsYou => Some(Icon::empty().path("icons/circle-alert.svg").size_4().text_color(cx.theme().warning).into_any_element()),
      SessionState::Done | SessionState::Idle => None,
    };
    // What the corner of the card says: that the assistant works, that a turn ended unseen, or else how long ago it last did anything.
    let (corner, corner_tint): (SharedString, Hsla) = match state {
      SessionState::Working => ("Working".into(), cx.theme().primary),
      SessionState::Done => ("Done".into(), cx.theme().success),
      SessionState::NeedsYou | SessionState::Idle => (age.clone().into(), muted),
    };
    let avatar = |look: Option<crate::components::AvatarLook>| {
      look.map(|look| {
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
      })
    };
    // The card with the details, which comes up at the right of the session whichever part of it the pointer is on.
    let detail = {
      let (title, project_name, program, branch, look) = (title.clone(), project_name.clone(), program.clone(), branch.clone(), look.clone());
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
              .rounded_sm()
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
          .rounded_lg()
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
      }
    };
    let (open_target, open_root) = (target.clone(), root.clone());
    // A right click: the project's settings, and for a conversation its deletion.
    let menu = {
      let workspace = cx.entity();
      let (settings_root, chat) = (root.clone(), if let Target::Chat(chat) = &target { Some(chat.clone()) } else { None });
      move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        let settings = workspace.clone();
        let settings_root = settings_root.clone();
        let menu = menu.item(
          PopupMenuItem::new("Project settings…")
            .icon(Icon::empty().path("icons/settings.svg"))
            .on_click(move |_, window, cx| settings.update(cx, |this, cx| this.open_project_modal(settings_root.clone(), window, cx))),
        );
        match chat.clone() {
          Some(chat) => {
            let workspace = workspace.clone();
            let archive_chat = chat.clone();
            let archive_workspace = workspace.clone();
            // Archiving sets the conversation aside without deleting it; an archived one can be brought back.
            menu
              .item(
                PopupMenuItem::new(if archived { "Unarchive conversation" } else { "Archive conversation" })
                  .icon(Icon::empty().path(if archived { "icons/archive-restore.svg" } else { "icons/archive.svg" }))
                  .on_click(move |_, _, cx| archive_workspace.update(cx, |this, cx| this.archive_chat(archive_chat.clone(), !archived, cx))),
              )
              .separator()
              .item(
                PopupMenuItem::new("Delete conversation")
                  .icon(Icon::empty().path("icons/trash-2.svg"))
                  .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.confirm_remove_chat(chat.clone(), window, cx))),
              )
          }
          None => menu,
        }
      }
    };
    let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let card = v_flex()
      .id(id.clone())
      .relative()
      .group("session-card")
      .w_full()
      // Compact: a thin padding, and rows that sit close together.
      .px_2p5()
      .py_2()
      .gap_1()
      .rounded_lg()
      .cursor_pointer()
      // No frame: the open conversation is filled, and the pointer fills the one it is on.
      .when(here, |card| card.bg(hover))
      .hover(|card| card.bg(hover))
      // The title first, with the mark of what the assistant is doing and the age after it.
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
          .children(mark.map(|mark| div().flex_none().child(mark)))
          .child(div().flex_none().text_xs().text_color(corner_tint).child(corner)),
      )
      // Under it the project with its letter, then the branch, so that it is clear which project a thread belongs to.
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .text_xs()
          .text_color(muted)
          .child(h_flex().min_w_0().gap_1p5().items_center().children(avatar(look)).child(div().min_w_0().truncate().child(project_name)))
          .child(
            h_flex()
              .flex_1()
              .min_w_0()
              .gap_1()
              .items_center()
              .child(Icon::empty().path(if branch.is_some() { "icons/git-branch.svg" } else { "icons/laptop.svg" }).size_3p5().flex_none())
              .child(div().min_w_0().truncate().child(branch.unwrap_or(program))),
          ),
      )
      .on_click(cx.listener(move |this, _, window, cx| match &open_target {
        Target::Chat(chat) => this.show_chat(chat, window, cx),
        Target::Terminal { tab, pane } => this.open_listed_terminal(open_root.clone(), *tab, pane, window, cx),
      }))
      .context_menu(menu)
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
      .into_any_element();
    card
  }
}
