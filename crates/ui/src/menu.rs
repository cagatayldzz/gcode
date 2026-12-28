//! The menus of right clicks and drop-down buttons. A menu is written once as a [`Menu`]; the application shows it as the system's
//! own menu, which looks at home and lies over everything, the web view included. Where that is not available (tests, other
//! systems) the Kit's menu draws the same entries.

use gpui_kit::{
  component::{
    button::Button,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    native_menu::NativeMenu,
    ElementExt as _, Icon, Side,
  },
  prelude::{FluentBuilder, *},
};
use gpui_kit::{
  div, font, point, px, Action, Anchor, AnyElement, App, Bounds, ClickEvent, Context, FocusHandle, Global, IntoElement, MouseButton, Pixels, Point,
  SharedString, TextRun, Window,
};
use std::{
  cell::{Cell, RefCell},
  rc::Rc,
};

/// The measures of the system's menus, which give no way to ask how tall one will be.
const SYSTEM_ROW: Pixels = px(24.);
const SYSTEM_LINE: Pixels = px(11.);
const SYSTEM_PADDING: Pixels = px(5.);

/// The space between a button and the system menu that opens above or under it. The system draws a menu's padding above the
/// point it is given, so what is seen between the two is this and that padding.
const SYSTEM_GAP: Pixels = px(4.);

/// The size of the letters in the system's menus, and the room beside them, for the same reason as the heights: the margin at
/// each end of a row, and what a column of ticks, a column of icons and the arrow of a submenu each add.
const SYSTEM_TEXT: Pixels = px(13.);
const SYSTEM_MARGIN: Pixels = px(15.);
const SYSTEM_TICKS: Pixels = px(12.);
const SYSTEM_ICONS: Pixels = px(22.);
const SYSTEM_ARROW: Pixels = px(20.);

/// What runs when a row without an action of its own is chosen.
type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What runs after whichever row was chosen.
type After = Rc<dyn Fn(&mut Window, &mut App)>;

/// The application shows the system's menus.
struct SystemMenus;

impl Global for SystemMenus {}

/// The handlers of the system menu that was opened last, by the number its row carries.
#[derive(Default)]
struct Picks(Vec<Handler>);

impl Global for Picks {}

/// A row of a system menu was chosen: its position among the handlers.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = menu, no_json)]
struct PickMenuRow {
  at: usize,
}

/// One row of a menu.
enum Entry {
  Item(PopupMenuItem),
  Separator,
  Label(SharedString),
  Submenu(Option<Icon>, SharedString, Menu),
}

/// The entries of a menu, with the calls of the Kit's menu builder.
#[derive(Default)]
pub(crate) struct Menu {
  entries: Vec<Entry>,
  /// Where the actions of the rows are dispatched from.
  context: Option<FocusHandle>,
  scrollable: bool,
  max_height: Option<Pixels>,
  check_side: Option<Side>,
}

impl FluentBuilder for Menu {}

impl Menu {
  /// A row.
  pub fn item(mut self, item: PopupMenuItem) -> Self {
    self.entries.push(Entry::Item(item));
    self
  }

  /// A row that dispatches `action`.
  pub fn menu(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
    self.item(PopupMenuItem::new(label).action(action))
  }

  /// A row with a tick.
  pub fn menu_with_check(self, label: impl Into<SharedString>, checked: bool, action: Box<dyn Action>) -> Self {
    self.item(PopupMenuItem::new(label).checked(checked).action(action))
  }

  /// A row with an icon.
  pub fn menu_with_icon(self, label: impl Into<SharedString>, icon: impl Into<Icon>, action: Box<dyn Action>) -> Self {
    self.item(PopupMenuItem::new(label).icon(icon.into()).action(action))
  }

  /// A line between rows.
  pub fn separator(mut self) -> Self {
    self.entries.push(Entry::Separator);
    self
  }

  /// A heading that cannot be chosen.
  pub fn label(mut self, label: impl Into<SharedString>) -> Self {
    self.entries.push(Entry::Label(label.into()));
    self
  }

  /// A row that opens more rows.
  pub fn submenu(
    self,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Menu, &mut Window, &mut App) -> Menu,
  ) -> Self {
    self.submenu_with_icon(None, label, window, cx, build)
  }

  /// A row with an icon that opens more rows.
  pub fn submenu_with_icon(
    mut self,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Menu, &mut Window, &mut App) -> Menu,
  ) -> Self {
    let rows = build(Menu::default(), window, cx);
    self.entries.push(Entry::Submenu(icon, label.into(), rows));
    self
  }

  /// Where the actions of the rows are dispatched from.
  pub fn action_context(mut self, focus: FocusHandle) -> Self {
    self.context = Some(focus);
    self
  }

  /// Which side the ticks of the drawn menu are on.
  pub fn check_side(mut self, side: Side) -> Self {
    self.check_side = Some(side);
    self
  }

  /// Lets a long drawn menu scroll.
  pub fn scrollable(mut self, scrollable: bool) -> Self {
    self.scrollable = scrollable;
    self
  }

  /// The tallest the drawn menu gets.
  pub fn max_h(mut self, height: impl Into<Pixels>) -> Self {
    self.max_height = Some(height.into());
    self
  }

  /// About how tall the system draws the menu: its rows, its lines and the space around them.
  fn system_height(&self) -> Pixels {
    let lines = self.entries.iter().filter(|entry| matches!(entry, Entry::Separator)).count();
    SYSTEM_ROW * (self.entries.len() - lines) as f32 + SYSTEM_LINE * lines as f32 + SYSTEM_PADDING * 2.
  }

  /// About how wide the system draws the menu: its longest name and the room beside it.
  fn system_width(&self, window: &Window) -> Pixels {
    let (mut text, mut ticks, mut icons, mut arrows) = (Pixels::ZERO, false, false, false);
    for entry in &self.entries {
      let label = match entry {
        Entry::Separator => continue,
        Entry::Label(label) => label.clone(),
        Entry::Submenu(icon, label, _) => {
          arrows = true;
          icons |= icon.is_some();
          label.clone()
        }
        Entry::Item(PopupMenuItem::Item { icon, label, checked, .. }) => {
          // A row has either a tick or an icon, as `system_row` makes it.
          ticks |= *checked;
          icons |= icon.is_some() && !checked;
          label.clone()
        }
        Entry::Item(PopupMenuItem::Label(label)) => label.clone(),
        Entry::Item(_) => continue,
      };
      let run = TextRun { len: label.len(), font: font(".SystemUIFont"), ..Default::default() };
      text = text.max(window.text_system().shape_line(label, SYSTEM_TEXT, &[run], None).width);
    }
    let room = |used: bool, width: Pixels| if used { width } else { Pixels::ZERO };
    SYSTEM_MARGIN * 2. + text + room(ticks, SYSTEM_TICKS) + room(icons, SYSTEM_ICONS) + room(arrows, SYSTEM_ARROW)
  }

  /// The same entries as the Kit's menu.
  fn drawn(self, mut popup: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    if let Some(focus) = self.context {
      popup = popup.action_context(focus);
    }
    if let Some(side) = self.check_side {
      popup = popup.check_side(side);
    }
    if let Some(height) = self.max_height {
      popup = popup.max_h(height);
    }
    popup = popup.scrollable(self.scrollable);
    for entry in self.entries {
      popup = match entry {
        Entry::Item(item) => popup.item(item),
        Entry::Separator => popup.separator(),
        Entry::Label(label) => popup.label(label),
        Entry::Submenu(icon, label, rows) => {
          // The builder runs once, when the submenu is made.
          let rows = RefCell::new(Some(rows));
          popup.submenu_with_icon(icon, label, window, cx, move |menu, window, cx| match rows.borrow_mut().take() {
            Some(rows) => rows.drawn(menu, window, cx),
            None => menu,
          })
        }
      };
    }
    popup
  }

  /// The same entries as a system menu; the handlers of its rows are kept in `picks`.
  fn system(self, picks: &mut Vec<Handler>) -> NativeMenu {
    let mut menu = NativeMenu::new();
    for entry in self.entries {
      menu = match entry {
        Entry::Separator => menu.separator(),
        // A heading is a row that cannot be chosen.
        Entry::Label(label) => menu.menu_with_disabled(label, true, Box::new(PickMenuRow { at: usize::MAX })),
        Entry::Submenu(_, label, rows) => menu.submenu(label, rows.system(picks)),
        Entry::Item(item) => system_row(menu, item, picks),
      };
    }
    menu
  }

  /// Opens the menu at `position` as a system menu.
  fn show(mut self, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    if let Some(focus) = self.context.take() {
      focus.focus(window, cx);
    }
    let mut picks = Vec::new();
    let menu = self.system(&mut picks);
    cx.set_global(Picks(picks));
    menu.show(position, window, cx);
  }

  /// Makes every row of this menu and of its submenus run `after` once its own handler ran.
  fn followed_by(&mut self, after: &After) {
    for entry in &mut self.entries {
      match entry {
        Entry::Item(PopupMenuItem::Item { handler, .. }) => {
          // A row without a handler only dispatches its action and is left as it is.
          if let Some(run) = handler.take() {
            let after = after.clone();
            *handler = Some(Rc::new(move |event, window, cx| {
              run(event, window, cx);
              after(window, cx);
            }));
          }
        }
        Entry::Submenu(_, _, rows) => rows.followed_by(after),
        _ => {}
      }
    }
  }
}

/// Opens a system menu that comes back after each choice. The system closes a menu as soon as a row is chosen and offers no way
/// to prevent that, so it is opened again at the same spot, built anew so that its ticks show the choice just made. It goes away
/// with a click outside it or Escape, which choose nothing.
fn show_staying(build: Build, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
  let mut menu = build(Menu::default(), window, cx);
  let after: After = Rc::new(move |window, _| {
    let build = build.clone();
    // The menu holds up the interface while it is open, so what the choice changed is drawn before it opens again. A frame's
    // callbacks run before it is drawn, hence the second one.
    window.on_next_frame(move |window, _| {
      window.on_next_frame(move |window, cx| show_staying(build, position, window, cx));
    });
    window.refresh();
  });
  menu.followed_by(&after);
  menu.show(position, window, cx);
}

/// One row of a system menu, from a row of the Kit's kind.
fn system_row(menu: NativeMenu, item: PopupMenuItem, picks: &mut Vec<Handler>) -> NativeMenu {
  let (icon, label, disabled, checked, action, handler) = match item {
    PopupMenuItem::Separator => return menu.separator(),
    PopupMenuItem::Label(label) => return menu.menu_with_disabled(label, true, Box::new(PickMenuRow { at: usize::MAX })),
    PopupMenuItem::Item { icon, label, disabled, checked, action, handler, .. } => (icon, label, disabled, checked, action, handler),
    // A row the application draws itself shows as the name it gives assistive technology.
    PopupMenuItem::ElementItem { icon, accessibility_label, disabled, checked, action, handler, .. } => {
      (icon, accessibility_label.unwrap_or_default(), disabled, checked, action, handler)
    }
    PopupMenuItem::Submenu { .. } => return menu,
  };
  let action: Box<dyn Action> = match handler {
    Some(handler) => {
      picks.push(handler);
      Box::new(PickMenuRow { at: picks.len() - 1 })
    }
    None => action.unwrap_or_else(|| Box::new(PickMenuRow { at: usize::MAX })),
  };
  // A system row has either a tick or an icon; the tick says more.
  match (icon, checked) {
    (Some(icon), false) => menu.menu_with_icon_disabled(label, icon, disabled, action),
    (_, true) => menu.menu_with_check(label, true, action),
    (None, false) => menu.menu_with_disabled(label, disabled, action),
  }
}

/// Shows menus as the system's own from now on, and runs what is chosen in them.
pub(crate) fn use_system_menus(cx: &mut App) {
  if !cfg!(target_os = "macos") {
    return;
  }
  cx.set_global(SystemMenus);
  cx.on_action(|pick: &PickMenuRow, cx| {
    let Some(handler) = cx.try_global::<Picks>().and_then(|picks| picks.0.get(pick.at)).cloned() else { return };
    // The window is busy dispatching the action; the handler runs right after.
    cx.defer(move |cx| {
      if let Some(window) = cx.active_window() {
        let _ = window.update(cx, |_, window, cx| handler(&ClickEvent::default(), window, cx));
      }
    });
  });
}

/// A right click menu written as a [`Menu`].
pub(crate) trait MenuOnRightClick: InteractiveElement + ParentElement + Styled + IntoElement + Sized + 'static {
  /// Opens the menu `build` gives on a right click.
  fn native_context_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static, cx: &App) -> AnyElement {
    if cx.has_global::<SystemMenus>() {
      return self
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
          let menu = build(Menu::default(), window, cx);
          if menu.entries.is_empty() {
            return;
          }
          // The innermost menu wins over one of an element around it.
          cx.stop_propagation();
          menu.show(event.position, window, cx);
        })
        .into_any_element();
    }
    self.context_menu(move |popup, window, cx| build(Menu::default(), window, cx).drawn(popup, window, cx)).into_any_element()
  }
}

impl<E: InteractiveElement + ParentElement + Styled + IntoElement + 'static> MenuOnRightClick for E {}

/// What gives the entries of a button's menu when it is opened.
type Build = Rc<dyn Fn(Menu, &mut Window, &mut App) -> Menu>;

/// A button with its menu. It decides which kind of menu to show while it is drawn, so that making one needs no context.
#[derive(IntoElement)]
pub(crate) struct DropdownButton {
  button: Button,
  anchor: Anchor,
  build: Build,
  /// Whether the system menu comes back after a choice, for choices that add up.
  stays: bool,
}

impl RenderOnce for DropdownButton {
  /// The button, opening the system's menu or the drawn one.
  fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
    let build = self.build;
    if cx.has_global::<SystemMenus>() {
      // A menu for several choices opens at the click, whatever its anchor.
      if self.stays {
        return self.button.on_click(move |event, window, cx| show_staying(build.clone(), event.position(), window, cx)).into_any_element();
      }
      // A menu that hangs from a left corner opens at the click, where the system puts it.
      if !matches!(self.anchor, Anchor::BottomLeft | Anchor::BottomRight | Anchor::TopRight) {
        return self
          .button
          .on_click(move |event, window, cx| build(Menu::default(), window, cx).show(event.position(), window, cx))
          .into_any_element();
      }
      // One that belongs above its button, or under it and leftward from its right edge, is placed by the button's own edges, so it opens at the same spot wherever the button is
      // pressed. The frame around the button records them, because a child of the button would change how the Kit lays it out.
      let bounds = Rc::new(Cell::new(Bounds::default()));
      let (measured, anchor) = (bounds.clone(), self.anchor);
      let button = self.button.on_click(move |_, window, cx| {
        let menu = build(Menu::default(), window, cx);
        let button = bounds.get();
        let (x, y) = match anchor {
          // The system hangs a menu down and to the right of the point it is given, so this one starts its own width before
          // the button's right edge.
          // Its padding reaches up from that point, so it is added twice to leave the same space as above a button.
          Anchor::TopRight => (button.right() - menu.system_width(window), button.bottom() + SYSTEM_GAP + SYSTEM_PADDING * 2.),
          // And one above the button starts its own height over it, with the left or the right edges in line.
          _ => {
            let x = if anchor == Anchor::BottomLeft { button.left() } else { button.right() - menu.system_width(window) };
            (x, button.top() - menu.system_height() - SYSTEM_GAP)
          }
        };
        menu.show(point(x, y), window, cx)
      });
      return div().flex().flex_none().child(button).on_prepaint(move |bounds, _, _| measured.set(bounds)).into_any_element();
    }
    self
      .button
      .dropdown_menu_with_anchor(self.anchor, move |popup, window, cx| build(Menu::default(), window, cx).drawn(popup, window, cx))
      .into_any_element()
  }
}

/// A button that opens a [`Menu`].
pub(crate) trait MenuButton {
  /// Opens the menu `build` gives when the button is pressed.
  fn native_dropdown_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton;

  /// The same, saying how the menu hangs: a top right anchor puts it under the button with their right edges in line, a bottom
  /// one over the button. The drawn menu hangs from that corner.
  fn native_dropdown_menu_with_anchor(self, anchor: Anchor, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton;

  /// A menu of choices that add up: the system's menu stays open until it is dismissed, so several can be made in one go. The
  /// drawn menu of other systems closes after each one.
  fn native_choices_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton;
}

impl MenuButton for Button {
  fn native_dropdown_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton {
    self.native_dropdown_menu_with_anchor(Anchor::TopLeft, build)
  }

  fn native_dropdown_menu_with_anchor(self, anchor: Anchor, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton {
    DropdownButton { button: self, anchor, build: Rc::new(build), stays: false }
  }

  fn native_choices_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> DropdownButton {
    DropdownButton { button: self, anchor: Anchor::TopLeft, build: Rc::new(build), stays: true }
  }
}
