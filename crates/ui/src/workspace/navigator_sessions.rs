//! The column beside the rail: a search field with the new thread button, and the sessions of every project below it, newest first,
//! one card each. The project filter is the button of the title band.

use super::activity::{Session, Target};
use super::*;
use crate::{activity_state::SessionState, components::avatar_look};
use gpui_kit::component::{
  menu::{PopupMenu, PopupMenuItem},
  tab::{Tab, TabBar},
};

impl Workspace {
  /// The column: the header, then the cards in one scrolling list.
  pub(super) fn render_navigator(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let cards = self.render_session_cards(cx);
    v_flex()
      .id("navigator")
      // The resizable panel around it gives the width and draws the line beside it.
      .size_full()
      .pt_2()
      .gap_2()
      .bg(crate::theme::surface(colors(cx).rail, cx))
      .child(self.render_navigator_header(cx))
      .child(self.render_threads_heading(cx))
      .child(div().id("navigator-sessions").flex_1().min_h_0().overflow_y_scroll().px_2().pb_2().child(v_flex().gap_2().children(cards)))
  }

  /// The heading of the list of threads, with the button that starts a new one at its right.
  fn render_threads_heading(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
      .flex_none()
      .px_3()
      .items_center()
      .justify_between()
      // The same segmented control as the Git panel's: the active conversations or the archived ones.
      .child(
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
      )
      .child(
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

  /// The project selector of the title band, right of the window buttons: the open project's name between a folder and a pair of
  /// chevrons. It opens the project menu, and is filled while the menu is open.
  pub(super) fn render_project_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let open = self.projects_menu_open;
    let slot = self.projects_menu_bounds.clone();
    // The project the cards are limited to, or "All projects" while no project limits them.
    let label: SharedString = self
      .navigator_project_filter
      .as_ref()
      .and_then(|path| self.projects.projects.iter().find(|project| &project.path == path))
      .map(|project| project.name().to_owned().into())
      .unwrap_or_else(|| "All projects".into());
    let button = Button::new("navigator-projects-filter")
      .ghost()
      .h_7()
      .min_w_40()
      .max_w_64()
      .px_2p5()
      .rounded_md()
      .cursor_pointer()
      // Raised at rest like the project picker of the thread column; filled like a chosen button of the rail while its menu is open.
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .when(open, |button| button.bg(palette.explorer_selected))
      .child(
        h_flex()
          .w_full()
          .gap_2()
          .items_center()
          .child(Icon::empty().path("icons/folder.svg").size_4().text_color(muted).flex_none())
          .child(div().flex_1().min_w_0().truncate().text_left().font_weight(FontWeight::SEMIBOLD).child(label))
          .child(Icon::empty().path("icons/chevrons-up-down.svg").size_4().text_color(muted).flex_none()),
      )
      .tooltip("Projects")
      .accessibility_label("Projects")
      .on_click(cx.listener(move |this, _, window, cx| this.set_projects_menu(!open, window, cx)));
    // The menu is placed under the button, whose place is measured here.
    div().flex_none().child(button).on_children_prepainted(move |bounds, _, _| {
      if let Some(bounds) = bounds.first() {
        slot.set(*bounds)
      }
    })
  }

  /// The sessions of every project that the search and the project filter leave, newest first.
  fn render_session_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let wanted = self.navigator_query(cx);
    let mut sessions = self.sessions(cx);
    sessions.retain(|session| {
      let in_project = self.navigator_project_filter.as_ref().is_none_or(|project| self.shown_as(&session.root) == project.as_path());
      // The tab chosen above the list: archived or active conversations.
      in_project
        && session.archived == self.navigator_archived
        && (wanted.is_empty() || session.title.to_lowercase().contains(&wanted) || session.project.to_lowercase().contains(&wanted))
    });
    sessions.sort_by_key(|session| session.idle);
    sessions.into_iter().map(|session| self.render_session_card(session, cx)).collect()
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
    let project_name: SharedString = if project_name.is_empty() { "Thread".into() } else { project_name };
    // What the assistant is doing: at work, asking for the user, or the mark of the program.
    // A finished or resting session has no mark: the program's star says nothing the card does not already.
    let mark = match state {
      SessionState::Working => Some(Spinner::new().xsmall().into_any_element()),
      SessionState::NeedsYou => Some(Icon::empty().path("icons/circle-alert.svg").size_4().text_color(cx.theme().warning).into_any_element()),
      SessionState::Done | SessionState::Idle => None,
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
            // Archiving sets the conversation aside without deleting it; an archived one can be brought back.
            menu
              .item(
                PopupMenuItem::new(if archived { "Unarchive conversation" } else { "Archive conversation" })
                  .icon(Icon::empty().path(if archived { "icons/archive-restore.svg" } else { "icons/archive.svg" }))
                  .on_click(move |_, _, cx| archive_chat.update(cx, |chat, cx| chat.set_archived(!archived, cx))),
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
      .px_2()
      .py_1p5()
      .gap_0p5()
      .rounded_lg()
      .border_1()
      .border_color(palette.border)
      .cursor_pointer()
      .when(here, |card| card.bg(hover))
      .hover(|card| card.bg(hover))
      .child(
        h_flex()
          .h_4()
          .gap_1p5()
          .items_center()
          .children(avatar(look))
          .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(project_name))
          .child(div().flex_none().text_xs().text_color(muted).child(age)),
      )
      .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .text_xs()
          .text_color(muted)
          .child(
            h_flex()
              .flex_1()
              .min_w_0()
              .gap_1p5()
              .items_center()
              .child(Icon::empty().path(if branch.is_some() { "icons/git-branch.svg" } else { "icons/laptop.svg" }).size_3p5().flex_none())
              .child(div().min_w_0().truncate().child(branch.unwrap_or(program))),
          )
          .children(mark.map(|mark| div().flex_none().child(mark))),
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
