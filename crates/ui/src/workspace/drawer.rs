//! The drawer under a conversation, with its row of tabs, and the shells of the panel at the right, which are apart from it.

use super::beside::Beside;
use super::browser_pane::{surface_tab, BrowserPlace};
use super::side_panel::SideShell;
use super::*;
use crate::components::{surface_picker, Surface};
use crate::menu::{Menu, MenuButton as _, MenuOnRightClick as _};
use crate::strings::tr;
use gpui_kit::component::menu::PopupMenuItem;

impl Workspace {
  /// The project whose shells the panel at the right shows: that of the conversation on screen, else the open one.
  pub(super) fn surface_project(&self, cx: &App) -> Option<PathBuf> {
    let asked = match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => Some(chat.read(cx).conversation.project.clone()),
      (None, Some(composer)) => Some(composer.project.clone()),
      (None, None) => None,
    };
    // A conversation of no project has no folder of its own to start a shell in.
    asked.filter(|path| self.projects.projects.iter().any(|project| &project.path == path)).or_else(|| self.projects.active.clone())
  }

  /// The shells of the panel on screen, for the project in view.
  pub(super) fn panel_shells(&self, cx: &App) -> Vec<Entity<Terminal>> {
    let (Some(owner), Some(project)) = (self.side_owner(cx), self.surface_project(cx)) else { return Vec::new() };
    let shells = self.side_shells.iter().filter(|shell| shell.owner == owner && shell.root == project);
    shells.map(|shell| shell.terminal.clone()).collect()
  }

  /// The shell on screen in the panel at the right, if one is.
  pub(super) fn shown_side_shell(&self, cx: &App) -> Option<Entity<Terminal>> {
    let id = self.side(cx)?.shell?;
    // One in the second panel is not on screen here.
    if self.beside(cx) == Some(Beside::Shell(id)) {
      return None;
    }
    self.panel_shells(cx).into_iter().find(|terminal| terminal.entity_id() == id)
  }

  /// Starts a shell in a tab of the panel at the right. It is not one of the drawer's: closing either leaves the other alone.
  pub(super) fn open_side_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.surface_project(cx) else {
      window.push_notification(Notification::info(tr("drawerChooseProject")), cx);
      return;
    };
    if !self.open_side(cx) {
      return;
    }
    let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
    let Some(owner) = self.side_owner(cx) else { return };
    self.side_panels.entry(owner.clone()).or_default().shell = Some(terminal.entity_id());
    self.side_shells.push(SideShell { owner, root, terminal: terminal.clone() });
    self.focus_pane(&terminal, window, cx);
    cx.notify();
  }

  /// The tabs of the panel's shells for the project in view.
  pub(super) fn side_shell_tabs(&self, cx: &mut Context<Self>) -> Vec<(Vec<EntityId>, AnyElement)> {
    let shells = self.panel_shells(cx);
    let on_screen = self.side(cx).and_then(|side| side.shell);
    let beside = self.beside(cx);
    shells
      .into_iter()
      .filter(|terminal| beside != Some(Beside::Shell(terminal.entity_id())))
      .map(|terminal| {
        let id = terminal.entity_id();
        let (chosen, closed) = (terminal.clone(), terminal.clone());
        let close =
          Button::new("side-shell-close").ghost().xsmall().icon(IconName::Close).accessibility_label(tr("commonCloseTheTerminal")).on_click(
            cx.listener(move |this, _, window, cx| {
              cx.stop_propagation();
              this.close_pane(closed.clone(), window, cx);
            }),
          );
        let tab = surface_tab(("side-shell", id), "icons/terminal.svg", terminal.read(cx).title(), on_screen == Some(id), close, cx)
          .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(side) = this.side_mut(cx) {
              side.shell = Some(chosen.entity_id());
            }
            this.focus_pane(&chosen, window, cx);
            cx.notify();
          }))
          .native_context_menu(self.beside_menu(Beside::Shell(id), cx), cx);
        (vec![id], tab)
      })
      .collect()
  }

  /// Takes a shell out of the panel at the right; a neighbor comes up in its place.
  pub(super) fn drop_side_shell(&mut self, terminal: &Entity<Terminal>, window: &mut Window, cx: &mut Context<Self>) {
    let Some(at) = self.side_shells.iter().position(|shell| shell.terminal == *terminal) else { return };
    let closed = self.side_shells.remove(at);
    let neighbor = self.side_shells.iter().rev().find(|shell| shell.owner == closed.owner && shell.root == closed.root);
    let neighbor = neighbor.map(|shell| shell.terminal.clone());
    let on_screen = self.side_owner(cx).as_ref() == Some(&closed.owner);
    let Some(side) = self.side_panels.get_mut(&closed.owner).filter(|side| side.shell == Some(terminal.entity_id())) else { return };
    side.shell = neighbor.as_ref().map(Entity::entity_id);
    // The keyboard does not stay with a shell that is gone, so shortcuts keep working. A panel off screen never had it.
    if on_screen {
      match neighbor {
        Some(shell) => self.focus_pane(&shell, window, cx),
        None => self.focus_handle.focus(window, cx),
      }
    }
  }

  /// The page on screen in the drawer: the chosen one, or the last one when no shell is left to show instead.
  pub(super) fn drawer_page(&self) -> Option<EntityId> {
    let mut pages = self.browsers.iter().filter(|tab| tab.place == BrowserPlace::Drawer).map(|tab| tab.view.entity_id());
    match self.drawer_browser {
      Some(chosen) if pages.any(|id| id == chosen) => Some(chosen),
      _ if self.arrangement().is_none() => self.browsers.iter().rev().find(|tab| tab.place == BrowserPlace::Drawer).map(|tab| tab.view.entity_id()),
      _ => None,
    }
  }

  /// Opens the drawer under the conversation, or under the one being written, with a shell on screen.
  pub(super) fn show_drawer_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.drawer_browser = None;
    if let Some(chat) = self.shown_chat.clone() {
      self.drawer_open = true;
      let project = chat.read(cx).conversation.project.clone();
      self.open_chat_project(project, window, cx);
    } else if self.composer.is_some() && !self.drawer_open {
      self.toggle_composer_terminal(window, cx);
    }
    if !self.drawer_shown() {
      return;
    }
    self.ensure_terminal(window, cx);
    self.focus_terminal(window, cx);
    cx.notify();
  }

  /// Another shell in the drawer: its first one, or one more tab.
  fn add_drawer_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.drawer_browser = None;
    if self.arrangement().is_some() {
      self.new_terminal(&NewTerminal, window, cx);
    } else {
      self.show_drawer_terminal(window, cx);
      // Showing waits for the terminals that were kept; asking for a new one does not.
      if self.arrangement().is_none() && self.drawer_shown() {
        self.new_terminal(&NewTerminal, window, cx);
      }
    }
  }

  /// The button after the drawer's tabs: another terminal or page.
  fn drawer_add_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity().downgrade();
    Button::new("drawer-add")
      .ghost()
      .xsmall()
      .flex_none()
      .icon(IconName::Plus)
      .tooltip(tr("drawerOpenInTheDrawer"))
      .accessibility_label(tr("drawerOpenInTheDrawer"))
      .native_dropdown_menu(move |menu: Menu, _, _| {
        let (terminal, browser) = (workspace.clone(), workspace.clone());
        menu
          .item(PopupMenuItem::new("Terminal").icon(Icon::empty().path("icons/terminal.svg")).on_click(move |_, window, cx| {
            let _ = terminal.update(cx, |this, cx| this.add_drawer_terminal(window, cx));
          }))
          .item(PopupMenuItem::new(tr("commonBrowser")).icon(Icon::empty().path("icons/globe.svg")).on_click(move |_, window, cx| {
            let _ = browser.update(cx, |this, cx| this.open_drawer_browser(window, cx));
          }))
      })
  }

  /// What the empty drawer offers: a shell or a page.
  fn drawer_picker(&self, cx: &mut Context<Self>) -> AnyElement {
    let (terminal, browser) = (cx.entity(), cx.entity());
    let surfaces = vec![
      Surface {
        id: "drawer-surface-terminal",
        title: "Terminal",
        about: tr("drawerShellUnder"),
        icon: "icons/terminal.svg",
        open: Box::new(move |window, cx| terminal.update(cx, |this, cx| this.add_drawer_terminal(window, cx))),
      },
      Surface {
        id: "drawer-surface-browser",
        title: tr("commonBrowser"),
        about: tr("commonPageSuchLocal"),
        icon: "icons/globe.svg",
        open: Box::new(move |window, cx| browser.update(cx, |this, cx| this.open_drawer_browser(window, cx))),
      },
    ];
    surface_picker(surfaces, cx).into_any_element()
  }

  /// The drawer: a row with a tab for every shell and page in it, the buttons that add one and give it the whole height, and under
  /// the row the tab on screen or the list of what can open.
  pub(super) fn render_drawer(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let page = self.drawer_page();
    let node = self.arrangement().and_then(Arrangement::current).cloned();
    let mut shells: Vec<(Vec<EntityId>, AnyElement)> = Vec::new();
    if let Some(arrangement) = self.arrangement() {
      for (index, tab) in arrangement.tabs.iter().enumerate() {
        let Some(first) = tab.panes().first().map(|terminal| (*terminal).clone()) else { continue };
        let id = first.entity_id();
        let close = Button::new("drawer-shell-close")
          .ghost()
          .xsmall()
          .cursor_pointer()
          .icon(IconName::Close)
          .accessibility_label(tr("commonCloseTheTerminal"))
          .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.close_terminal_tab(index, window, cx);
          }));
        let active = page.is_none() && index == arrangement.active;
        let panes = tab.panes().iter().map(|terminal| terminal.entity_id()).collect();
        shells.push((
          panes,
          surface_tab(("drawer-shell", id), "icons/terminal.svg", first.read(cx).title(), active, close, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
              this.drawer_browser = None;
              this.select_terminal_tab(index, window, cx);
            }))
            .into_any_element(),
        ));
      }
    }
    let tabs = self.surface_row(shells, BrowserPlace::Drawer, page, None, cx);
    let shown = page.and_then(|id| self.browsers.iter().find(|tab| tab.view.entity_id() == id));
    // A lone shell has its tools in the row of tabs, where they cover none of its text. Split shells each keep their own over
    // them, so that it is clear which one a button works on.
    let lone = match (shown, &node) {
      (None, Some(Node::Pane(terminal))) => Some(terminal.clone()),
      _ => None,
    };
    let tools = lone.as_ref().map(|terminal| self.pane_tools(terminal, cx));
    let content = match (shown, node, self.terminal_root()) {
      (Some(tab), ..) => tab.view.clone().into_any_element(),
      (None, Some(node), Some(root)) => self.render_pane_node(&node, lone.is_none(), false, &root.to_string_lossy(), cx),
      _ => self.drawer_picker(cx),
    };
    let maximized = self.drawer_maximized;
    let (icon, tip) =
      if maximized { ("icons/minimize-2.svg", tr("drawerRestoreDrawer")) } else { ("icons/maximize-2.svg", tr("drawerMaximizeDrawer")) };
    v_flex()
      .size_full()
      .bg(crate::theme::surface(palette.background, cx))
      .child(
        h_flex()
          .flex_none()
          // As high as the row of tabs of the side panel, so that the tabs keep clear of the line above them.
          .h_10()
          .px_2()
          .gap_1()
          .items_center()
          // Above the drawer the handle of the split already draws a line, and a second one would look brighter than the one
          // below. Maximized, the drawer has no handle and draws its own.
          .when(maximized, |row| row.border_t_1())
          // No line under the row: the tabs and what they show read as one surface.
          .border_color(palette.border)
          .child(h_flex().id("drawer-tabs").min_w_0().gap_1().items_center().overflow_x_scroll().children(tabs))
          .child(self.drawer_add_button(cx))
          .child(div().flex_1())
          // The same small buttons, set as far apart as those of the side panel, so that the two panels match.
          .child(
            h_flex()
              .flex_none()
              .gap_2()
              .items_center()
              // The shell's own tools, set off by a line from the buttons of the drawer.
              .children(tools.map(|tools| h_flex().gap_2().items_center().children(tools).child(div().w_px().h_4().bg(palette.border))))
              .child(Button::new("drawer-maximize").ghost().xsmall().icon(Icon::empty().path(icon)).tooltip(tip).on_click(cx.listener(
                move |this, _, _, cx| {
                  this.drawer_maximized = !maximized;
                  cx.notify();
                },
              )))
              // Closes the drawer; its shells and pages keep running.
              .child(
                Button::new("drawer-close")
                  .ghost()
                  .xsmall()
                  .cursor_pointer()
                  .icon(IconName::Close)
                  .tooltip(tr("drawerCloseDrawer"))
                  .accessibility_label(tr("drawerCloseDrawer"))
                  .on_click(cx.listener(|this, _, window, cx| this.hide_terminal(window, cx))),
              ),
          ),
      )
      .child(div().flex_1().min_h_0().w_full().child(content))
      .into_any_element()
  }
}
