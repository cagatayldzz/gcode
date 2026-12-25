//! The message box that conversations and the window of a new conversation share: a soft card with the text, the plus button, the
//! model and permission buttons (see `model_card.rs`) at the left and the send button at the right.

use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::{InlineTokenHoverEvent, Textarea, TextareaState},
    label::Label,
    popover::Popover,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;

/// The fewest and the most lines of text a message box shows: it grows with the text and scrolls only beyond the last.
pub(crate) const MESSAGE_LINES: (usize, usize) = (2, 8);

/// Writes `text` into a message box and leaves the cursor after it. Setting the value alone puts the cursor at the start of a box of
/// several lines, where the next letter or attachment would then go before what was already written.
pub(crate) fn write(input: &mut TextareaState, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<TextareaState>) {
  input.set_value(text.into(), window, cx);
  let end = input.value().len();
  input.set_selected_range(end..end, cx);
}

/// A box that floats over the window, as the menus of the message box do.
pub(crate) fn float_box(cx: &App) -> Div {
  v_flex()
    .p_1()
    .rounded_md()
    .border_1()
    .border_color(colors(cx).border)
    .bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover))
    .shadow_lg()
    .occlude()
}

/// One row of such a menu: a mark, what it is, under it what it means, and a tick when it is chosen.
pub(crate) fn menu_row(id: impl Into<SharedString>, icon: Icon, title: SharedString, about: SharedString, checked: bool, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  h_flex()
    .id(id.into())
    .w_full()
    .gap_2p5()
    .px_2()
    .py_1p5()
    .items_start()
    .rounded_md()
    .cursor_pointer()
    .hover(|row| row.bg(palette.hover))
    .child(div().pt_0p5().flex_none().child(icon.size_4()))
    .child(v_flex().flex_1().min_w_0().child(Label::new(title)).child(div().text_xs().text_color(muted).child(about)))
    .children(checked.then(|| Icon::new(IconName::Check).size_3p5().flex_none()))
}

/// The fill of the buttons at the left of the box, which sets them apart from the text over them.
pub(crate) fn chip(button: Button, cx: &App) -> Button {
  button.ghost().small().h_7().rounded_md().cursor_pointer().bg(crate::theme::raised(colors(cx).hover, cx))
}

/// The plus button: what can be added to a message. `plan` says whether plan mode is on and whether it may be changed; `None`
/// for an assistant without one.
pub(crate) fn plus_button(
  id: &'static str,
  plan: Option<bool>,
  on_pick: impl Fn(bool, &mut Window, &mut App) + 'static,
  on_plan: impl Fn(bool, &mut Window, &mut App) + 'static,
  cx: &App,
) -> AnyElement {
  let (on_pick, on_plan) = (Rc::new(on_pick), Rc::new(on_plan));
  let muted = cx.theme().muted_foreground;
  let trigger = chip(Button::new(id), cx)
    .size_7()
    .icon(Icon::empty().path("icons/plus.svg").text_color(muted))
    .accessibility_label(tr("messageBoxAdd"))
    .tooltip(tr("messageBoxAdd"));
  Popover::new(SharedString::from(format!("{id}-popover")))
    // The box sits at the bottom of the window, so the menu opens upward.
    .anchor(Anchor::BottomLeft)
    .appearance(false)
    .trigger(trigger)
    .content(move |_, _, cx| {
      let row = |name: &'static str, icon: &'static str, title: &'static str, about: &'static str, checked: bool| {
        menu_row(name, Icon::empty().path(icon), tr(title).into(), tr(about).into(), checked, cx)
      };
      let files = row("add-files", "icons/file.svg", "messageBoxUploadFile", "messageBoxAttachImages", false);
      let folder = row("add-folder", "icons/folder.svg", "messageBoxUploadFolder", "messageBoxAttachFolder", false);
      let planning = plan.map(|on| (row("add-plan", "icons/list-checks.svg", "messageBoxPlanMode", "messageBoxReviewPlan", on), on));
      let heading = div().px_2().py_1().text_xs().text_color(cx.theme().muted_foreground).child(tr("messageBoxAdd"));
      let pick = |directories: bool| {
        let on_pick = on_pick.clone();
        cx.listener(move |menu, _: &ClickEvent, window, cx| {
          menu.dismiss(window, cx);
          on_pick(directories, window, cx);
        })
      };
      let (files, folder) = (files.on_click(pick(false)), folder.on_click(pick(true)));
      let planning = planning.map(|(row, on)| {
        let on_plan = on_plan.clone();
        row.on_click(cx.listener(move |menu, _, window, cx| {
          menu.dismiss(window, cx);
          on_plan(!on, window, cx);
        }))
      });
      float_box(cx).w_64().child(heading).child(files).child(folder).children(planning)
    })
    .into_any_element()
}

/// The card around the field: the text above, with a row of attachments over it when there are any, and below it `left` and
/// `right` in one row. A faint frame keeps it light on the page; while the field has the keyboard, the frame takes a soft focus color.
pub(crate) fn message_card_with(
  top: Option<AnyElement>,
  input: &Entity<TextareaState>,
  left: impl IntoElement,
  right: impl IntoElement,
  on_paste: impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static,
  on_mark_hover: impl Fn(&InlineTokenHoverEvent, &mut Window, &mut App) + 'static,
  window: &Window,
  cx: &App,
) -> impl IntoElement + Styled {
  let palette = colors(cx);
  // The field is drawn without its own frame, so the card shows the focus the way other fields of the app do.
  let focused = input.read(cx).focus_handle(cx).is_focused(window);
  let frame = if focused { cx.theme().ring.opacity(FOCUS_FRAME_OPACITY) } else { palette.border };
  v_flex()
    .id("message-box")
    .test_support()
    .w_full()
    .p_2()
    .gap_1()
    .rounded_md()
    .border_1()
    .border_color(frame)
    // Filled like the page, as the other cards are: the frame alone marks the box.
    .bg(crate::theme::raised(palette.background, cx))
    .children(top)
    // A long paste is taken over by the owner of the box before the field would lay all of it out.
    // The marks of attachments are underlined tokens of the field, and resting on one shows what it stands for.
    .child(Textarea::new(input).appearance(false).on_paste(on_paste).token(crate::attachment_view::mark_token).on_token_hover(on_mark_hover))
    .child(h_flex().gap_1().items_center().child(left).child(div().flex_1()).child(right))
}

/// Types the mark of a long paste in place of the selection and keeps its text in `kept`. Returns whether it did; anything else is left
/// for the field to paste as usual.
pub(crate) fn fold_paste(
  clipboard: &ClipboardItem,
  input: &Entity<TextareaState>,
  kept: &mut Vec<String>,
  window: &mut Window,
  cx: &mut App,
) -> bool {
  let Some(text) = clipboard.text().filter(|text| crate::pasted::is_long(text)) else { return false };
  let mark = crate::pasted::keep(&text, kept);
  input.update(cx, |input, cx| input.replace(mark, window, cx));
  true
}

/// How strong the frame of the box is while it has the keyboard: enough to tell, without a bright line around what is read.
const FOCUS_FRAME_OPACITY: f32 = 0.3;

/// How much of its color a filled button of the message box keeps under the pointer.
const HOVER_OPACITY: f32 = 0.8;

/// Fills a button of the message box with `color`, which fades a little under the pointer and while pressed.
fn filled(button: Button, color: Hsla, cx: &App) -> Button {
  let faded = color.opacity(HOVER_OPACITY);
  button
    .custom(ButtonCustomVariant::new(cx).color(color).foreground(colors(cx).on_accent).hover(faded).active(faded))
    // The kit only tints a custom button at rest, so the full color is set here; its hover color still applies over it.
    .bg(color)
}

/// The stop button, in the place of the send button while the agent works and nothing is written: red, as it ends the work.
pub(crate) fn stop_button(id: &'static str, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, cx: &App) -> Button {
  filled(Button::new(id), cx.theme().danger, cx)
    .cursor_pointer()
    .small()
    .size_7()
    .rounded_md()
    .icon(Icon::empty().path("icons/square.svg"))
    .tooltip(tr("commonStop"))
    .on_click(on_click)
}

/// The send button of the message box, the same in a conversation and in the window of a new one: a small gray arrow while there
/// is nothing to send, and a light button that says Send once there is.
pub(crate) fn send_button(
  id: &'static str,
  written: bool,
  tooltip: &'static str,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
  cx: &App,
) -> Button {
  // The theme's own background is see-through, so the letters on the light fill take it made solid.
  let (fill, letters) = (cx.theme().foreground, Hsla { a: 1., ..cx.theme().background });
  let faded = fill.opacity(HOVER_OPACITY);
  Button::new(id)
    .cursor_pointer()
    .small()
    .h_7()
    .rounded_md()
    .icon(Icon::empty().path("icons/chevron-up.svg"))
    .when(written, |button| {
      button.custom(ButtonCustomVariant::new(cx).color(fill).foreground(letters).hover(faded).active(faded)).bg(fill).label(tr("commonSend"))
    })
    .when(!written, |button| button.ghost().size_7().bg(crate::theme::raised(colors(cx).hover, cx)))
    .tooltip(tooltip)
    .on_click(on_click)
}
