//! The message box that conversations and the window of a new conversation share: a soft card with the text, the attach button at
//! the left, and the model button (see `model_card.rs`) and the send button at the right.

use crate::menu::MenuButton as _;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::{InlineTokenHoverEvent, Textarea, TextareaState},
    menu::PopupMenuItem,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;

/// The fewest and the most lines of text a message box shows: it grows with the text and scrolls only beyond the last.
pub(crate) const MESSAGE_LINES: (usize, usize) = (3, 8);

/// Writes `text` into a message box and leaves the cursor after it. Setting the value alone puts the cursor at the start of a box of
/// several lines, where the next letter or attachment would then go before what was already written.
pub(crate) fn write(input: &mut TextareaState, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<TextareaState>) {
  input.set_value(text.into(), window, cx);
  let end = input.value().len();
  input.set_selected_range(end..end, cx);
}

/// The attach button: a paperclip that offers files or a folder.
pub(crate) fn attach_button(id: &'static str, on_pick: impl Fn(bool, &mut Window, &mut App) + 'static, cx: &App) -> impl IntoElement {
  let on_pick = Rc::new(on_pick);
  let muted = cx.theme().muted_foreground;
  Button::new(id)
    .cursor_pointer()
    .ghost()
    .small()
    .size_7()
    .rounded_md()
    .icon(Icon::empty().path("icons/paperclip.svg").text_color(muted))
    .tooltip(tr("messageBoxAttachFiles"))
    .native_dropdown_menu_with_anchor(
      // The box sits at the bottom of the window, so the menu opens upward.
      Anchor::BottomLeft,
      move |menu, _, _| {
        let (files, folder) = (on_pick.clone(), on_pick.clone());
        menu
          .item(
            PopupMenuItem::new(tr("messageBoxFiles"))
              .icon(Icon::empty().path("icons/file.svg"))
              .on_click(move |_, window, cx| files(false, window, cx)),
          )
          .item(
            PopupMenuItem::new(tr("messageBoxFolder"))
              .icon(Icon::empty().path("icons/folder.svg"))
              .on_click(move |_, window, cx| folder(true, window, cx)),
          )
      },
    )
}

/// The card around the field: the text above, with a row of attachments over it when there are any, and below it `left` and
/// `right` in one row. A faint frame keeps it light on the page; while the field has the keyboard, the frame takes the focus color.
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
  let frame = if input.read(cx).focus_handle(cx).is_focused(window) { cx.theme().ring } else { palette.border };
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

/// The send button of the message box, the same in a conversation and in the window of a new one: gray but filled while there
/// is nothing to send, so that it reads as a button even then, and accent-colored once there is.
pub(crate) fn send_button(
  id: &'static str,
  written: bool,
  tooltip: &'static str,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
  cx: &App,
) -> Button {
  Button::new(id)
    .cursor_pointer()
    .small()
    .size_7()
    .rounded_md()
    // The accent and not the primary color, which is green in some themes.
    .when(written, |button| filled(button, colors(cx).accent, cx))
    .when(!written, |button| button.ghost().bg(crate::theme::raised(colors(cx).hover, cx)))
    .icon(Icon::empty().path("icons/arrow-up.svg"))
    .tooltip(tooltip)
    .on_click(on_click)
}
