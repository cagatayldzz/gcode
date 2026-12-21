//! The Kit's dock appearance with one change: its panels leave the window's color to the window. The Kit paints every panel with
//! the window color; in a see-through window that second translucent layer would make the editor all but solid.

use gpui_kit::base::ResizeHandleContext;
use gpui_kit::component::dock::{
  BasePanelView, DockArea, DockAreaRenderer, DockContext, DockPlacement, DockSkin, DropIndicator, NodeId, PanelState, TabGroupContext,
  TabGroupRenderer,
};
use gpui_kit::{component::ActiveTheme as _, *};
use std::{rc::Rc, sync::Arc};

/// The Kit's skin, asked for everything.
struct SeeThroughDock(Rc<DockSkin>);

/// The Kit's tab groups with the fill of their frame replaced.
struct SeeThroughGroup(Rc<dyn TabGroupRenderer>);

/// A dock area wearing this appearance.
pub(crate) fn dock_area(id: &'static str, window: &mut Window, cx: &mut App) -> Entity<DockArea> {
  cx.new(|cx| {
    let skin = Rc::new(SeeThroughDock(DockSkin::new(cx)));
    DockArea::new(id, Some(1), window, cx).with_renderer(skin)
  })
}

// Every part is the Kit's own; only the frame of a tab group differs.
impl DockAreaRenderer for SeeThroughDock {
  /// The area's outer frame.
  fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    self.0.frame(window, cx)
  }

  /// The frame of a split.
  fn split_frame(&self, node: NodeId, axis: Axis, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    self.0.split_frame(node, axis, window, cx)
  }

  /// The frame of the middle of the area.
  fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    self.0.center_frame(window, cx)
  }

  /// The handle between two parts of a split.
  fn render_split_handle(&self, handle: &ResizeHandleContext, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    self.0.render_split_handle(handle, window, cx)
  }

  /// How much of a closed dock stays.
  fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
    self.0.closed_dock_extent(placement)
  }

  /// One side dock around its content.
  fn render_dock(&self, dock: &DockContext, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
    self.0.render_dock(dock, content, window, cx)
  }

  /// What stands in for a saved panel that cannot be built.
  fn build_placeholder(&self, state: &PanelState, window: &mut Window, cx: &mut App) -> Option<Arc<dyn BasePanelView>> {
    self.0.build_placeholder(state, window, cx)
  }

  /// The tab groups, wrapped.
  fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
    Rc::new(SeeThroughGroup(self.0.tab_group_renderer()))
  }
}

// As above: the Kit draws, and the fill is settled by the window.
impl TabGroupRenderer for SeeThroughGroup {
  /// The group's outer frame, filled only while the window is solid.
  fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let background = crate::theme::surface(cx.theme().background, cx);
    self.0.frame(group, window, cx).bg(background)
  }

  /// The frame around the shown panel.
  fn content_frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    self.0.content_frame(group, window, cx)
  }

  /// The row of tabs.
  fn render_tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
    self.0.render_tab_bar(group, window, cx)
  }

  /// The shown panel.
  fn render_active_panel(&self, panel: AnyView, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
    self.0.render_active_panel(panel, group, window, cx)
  }

  /// Where a dragged panel would land.
  fn render_drop_indicator(&self, indicator: DropIndicator, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    self.0.render_drop_indicator(indicator, window, cx)
  }

  /// A group without panels.
  fn render_empty(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    self.0.render_empty(group, window, cx)
  }
}
