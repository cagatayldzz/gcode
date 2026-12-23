//! The update badges of the rail: the app's own, rendered in both the workspace and the simulation, and the shell other updates share.

use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    ActiveTheme as _, Disableable as _, Icon, IconName, Placement, Sizable as _,
  },
  *,
};

/// The visible states of a download that can be started from the sidebar.
#[derive(Clone, Copy)]
pub enum UpdatePhase {
  Available,
  Downloading,
  Verifying,
  Ready,
}

/// Render the update control with the same geometry and accessible status in both windows.
pub fn update_control(phase: UpdatePhase, hover: Hsla, cx: &App, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button {
  let theme = cx.theme();
  let foreground = theme.primary_foreground;
  let spinner = || Spinner::new().small().color(foreground).into_any_element();
  // Keep the badge in the same position while its status and available action change.
  let (label, glyph, working) = match phase {
    UpdatePhase::Available => {
      ("Update available", Icon::empty().path("icons/download.svg").size_4().text_color(foreground).into_any_element(), false)
    }
    UpdatePhase::Downloading => ("Downloading update…", spinner(), true),
    UpdatePhase::Verifying => ("Verifying update…", spinner(), true),
    UpdatePhase::Ready => ("Restart to finish the update", Icon::new(IconName::Check).size_4().text_color(foreground).into_any_element(), false),
  };
  rail_badge("rail-update", glyph, label, working, hover, cx, on_click)
}

/// The rail's blue round badge: the glyph in its circle, named by the label for the tooltip and assistive technology. While
/// `working` it takes no clicks.
pub fn rail_badge(
  id: impl Into<ElementId>,
  glyph: AnyElement,
  label: impl Into<SharedString>,
  working: bool,
  hover: Hsla,
  cx: &App,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
  let theme = cx.theme();
  let foreground = theme.primary_foreground;
  let label: SharedString = label.into();
  Button::new(id)
    .custom(ButtonCustomVariant::new(cx).color(gpui_kit::transparent_black()).foreground(foreground).hover(hover).active(hover))
    .size_9()
    .p_0()
    .rounded_md()
    .child(h_flex().size_7().items_center().justify_center().rounded_full().bg(theme.primary).child(glyph))
    .accessibility_label(label.clone())
    .tooltip(label)
    .tooltip_placement(Placement::Right)
    .disabled(working)
    .on_click(on_click)
}
