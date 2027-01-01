//! The second panel at the right: one tab of the panel moved into a column of its own, so that two of its surfaces are seen at
//! once, such as a device beside a shell. The tab stays the panel's own; only where it is drawn changes.

use super::browser_pane::{surface_tab, BrowserPlace};
use super::side_views::SideView;
use super::*;
use crate::menu::{Menu, MenuOnRightClick as _};
use crate::strings::tr;
use gpui_kit::component::menu::PopupMenuItem;

/// The tab that has the second panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Beside {
  Shell(EntityId),
  Page(EntityId),
  Devices,
  View(SideView),
}

impl Workspace {
  /// The tab in the second panel. What was closed since it moved there counts for nothing, so no way of closing has to know about
  /// this panel.
  pub(super) fn beside(&self, cx: &App) -> Option<Beside> {
    let side = self.side(cx)?;
    let beside = side.beside?;
    let there = match beside {
      Beside::Shell(id) => self.panel_shells(cx).iter().any(|terminal| terminal.entity_id() == id),
      Beside::Page(id) => {
        let owner = self.side_owner(cx);
        self.browsers.iter().any(|tab| tab.view.entity_id() == id && tab.place == BrowserPlace::Side && tab.owner == owner)
      }
      Beside::Devices => side.devices,
      Beside::View(view) => self.has_side_view(view, cx),
    };
    there.then_some(beside)
  }

  /// The page the panel itself shows: the chosen one, unless it moved to the second panel or a shell is on screen.
  pub(super) fn side_page(&self, cx: &App) -> Option<EntityId> {
    let page = self.side(cx)?.browser?;
    (self.shown_side_shell(cx).is_none() && self.beside(cx) != Some(Beside::Page(page))).then_some(page)
  }

  /// The view the panel itself shows when no shell or page is chosen over it.
  pub(super) fn side_main_view(&self, cx: &App) -> Option<SideView> {
    self.side(cx)?.view.filter(|view| self.beside(cx) != Some(Beside::View(*view)))
  }

  /// Moves a tab into the second panel. When it was on screen in the panel, another tab comes up in its place.
  fn move_beside(&mut self, beside: Beside, window: &mut Window, cx: &mut Context<Self>) {
    let Some(side) = self.side_mut(cx) else { return };
    side.beside = Some(beside);
    // The second panel stands next to the first, which a maximized one still does.
    match beside {
      Beside::Shell(id) if side.shell == Some(id) => side.shell = None,
      Beside::Page(id) if side.browser == Some(id) => side.browser = None,
      Beside::View(view) if side.view == Some(view) => side.view = None,
      _ => {}
    }
    self.fill_side(cx);
    // The keyboard does not stay with a tab that left its place.
    self.focus_handle.focus(window, cx);
    if beside == Beside::View(SideView::Diff) {
      self.reload_side_diff(cx);
    }
    cx.notify();
  }

  /// Gives a panel that shows nothing the first of its other tabs, so that it does not offer to open what is open already.
  fn fill_side(&mut self, cx: &mut Context<Self>) {
    let beside = self.beside(cx);
    let Some(side) = self.side(cx) else { return };
    let devices = side.devices && beside != Some(Beside::Devices);
    if self.shown_side_shell(cx).is_some() || self.side_page(cx).is_some() || self.side_main_view(cx).is_some() || devices {
      return;
    }
    let shell = self.panel_shells(cx).iter().rev().map(Entity::entity_id).find(|id| beside != Some(Beside::Shell(*id)));
    let owner = self.side_owner(cx);
    let page = self
      .browsers
      .iter()
      .rev()
      .filter(|tab| tab.place == BrowserPlace::Side && tab.owner == owner)
      .map(|tab| tab.view.entity_id())
      .find(|id| beside != Some(Beside::Page(*id)));
    let view = [SideView::Code, SideView::Diff, SideView::Design]
      .into_iter()
      .find(|view| beside != Some(Beside::View(*view)) && self.has_side_view(*view, cx));
    if let Some(side) = self.side_mut(cx) {
      (side.shell, side.browser, side.view) = match (shell, page, view) {
        (Some(shell), ..) => (Some(shell), None, None),
        (None, Some(page), _) => (None, Some(page), None),
        (None, None, view) => (None, None, view),
      };
    }
  }

  /// Brings the tab of the second panel back and puts it on screen.
  fn move_back(&mut self, cx: &mut Context<Self>) {
    let beside = self.beside(cx);
    let Some(side) = self.side_mut(cx) else { return };
    side.beside = None;
    match beside {
      Some(Beside::Shell(id)) => (side.shell, side.browser) = (Some(id), None),
      Some(Beside::Page(id)) => (side.shell, side.browser) = (None, Some(id)),
      Some(Beside::View(view)) => (side.shell, side.browser, side.view) = (None, None, Some(view)),
      Some(Beside::Devices) => (side.shell, side.browser, side.view) = (None, None, None),
      None => {}
    }
    cx.notify();
  }

  /// The right click menu of one of the panel's tabs.
  pub(super) fn beside_menu(&self, beside: Beside, cx: &mut Context<Self>) -> impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static {
    let workspace = cx.entity().downgrade();
    move |menu, _, _| {
      let workspace = workspace.clone();
      menu.item(PopupMenuItem::new(tr("besideOpenNewPanel")).icon(Icon::empty().path("icons/columns-2.svg")).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.move_beside(beside, window, cx));
      }))
    }
  }

  /// The second panel: the row with its tab, and under it what the tab shows.
  pub(super) fn render_beside(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let beside = self.beside(cx)?;
    let (icon, title, content) = match beside {
      Beside::Shell(id) => {
        let terminal = self.panel_shells(cx).into_iter().find(|terminal| terminal.entity_id() == id)?;
        let title = terminal.read(cx).title();
        ("icons/terminal.svg", title, self.render_pane(&terminal, false, false, cx))
      }
      Beside::Page(id) => {
        let view = self.browsers.iter().find(|tab| tab.view.entity_id() == id)?.view.clone();
        ("icons/globe.svg", view.read(cx).title(), view.into_any_element())
      }
      Beside::Devices => ("icons/smartphone.svg", tr("commonDevice").into(), self.render_devices(cx)),
      Beside::View(view) => {
        let (icon, title) = match view {
          SideView::Diff => ("icons/file-diff.svg", tr("commonDiff")),
          SideView::Code => ("icons/code-xml.svg", tr("commonCode")),
          SideView::Design => ("icons/palette.svg", tr("commonDesign")),
        };
        (icon, title.into(), self.render_side_view_of(view, cx)?)
      }
    };
    let close = Button::new("beside-back")
      .ghost()
      .xsmall()
      .icon(IconName::Close)
      .tooltip(tr("besideMoveBack"))
      .accessibility_label(tr("besideMoveBack"))
      .on_click(cx.listener(|this, _, _, cx| {
        cx.stop_propagation();
        this.move_back(cx);
      }));
    let workspace = cx.entity().downgrade();
    let tab = surface_tab("beside-tab", icon, title, true, close, cx).native_context_menu(
      move |menu, _, _| {
        let workspace = workspace.clone();
        menu.item(PopupMenuItem::new(tr("besideMoveBack")).on_click(move |_, _, cx| {
          let _ = workspace.update(cx, |this, cx| this.move_back(cx));
        }))
      },
      cx,
    );
    let palette = colors(cx);
    Some(
      v_flex()
        .size_full()
        .border_l_1()
        .border_color(palette.border)
        .child(h_flex().flex_none().h_10().px_2().items_center().border_b_1().border_color(palette.border).child(tab))
        .child(div().flex_1().min_h_0().w_full().child(content))
        .into_any_element(),
    )
  }
}
