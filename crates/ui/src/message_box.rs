//! The message box that conversations and the window of a new conversation share: a soft card with the text, the attach button at
//! the left, and the model button (see `model_card.rs`) and the send button at the right.

use crate::menu::MenuButton as _;
use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::{Textarea, TextareaState},
    menu::PopupMenuItem,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;

/// The fewest and the most lines of text a message box shows: it grows with the text and scrolls only beyond the last.
pub(crate) const MESSAGE_LINES: (usize, usize) = (3, 8);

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
    .tooltip("Attach files or a folder")
    .native_dropdown_menu_with_anchor(
      // The box sits at the bottom of the window, so the menu opens upward.
      Anchor::BottomLeft,
      move |menu, _, _| {
        let (files, folder) = (on_pick.clone(), on_pick.clone());
        menu
          .item(PopupMenuItem::new("Files…").icon(Icon::empty().path("icons/file.svg")).on_click(move |_, window, cx| files(false, window, cx)))
          .item(PopupMenuItem::new("Folder…").icon(Icon::empty().path("icons/folder.svg")).on_click(move |_, window, cx| folder(true, window, cx)))
      },
    )
}

/// The card around the field: the text above, with a row of attached pictures over it when there are any, and below it `left` and
/// `right` in one row. A faint frame keeps it light on the page; while the field has the keyboard, the frame takes the focus color.
pub(crate) fn message_card_with(
  top: Option<AnyElement>,
  input: &Entity<TextareaState>,
  left: impl IntoElement,
  right: impl IntoElement,
  on_paste: impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static,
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
    .bg(crate::theme::raised(palette.surface, cx))
    .children(top)
    // A long paste is taken over by the owner of the box before the field would lay all of it out.
    .child(Textarea::new(input).appearance(false).on_paste(on_paste))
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
    .tooltip("Stop")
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

/// The number of a picture in the corner of its tile, the same as in its `[Image #N]` mark. Dark under white, to be read over
/// any picture.
pub(crate) fn picture_number(number: usize) -> Div {
  div()
    .absolute()
    .bottom_1()
    .left_1()
    .px_1()
    .rounded_sm()
    .bg(gpui_kit::black().opacity(0.6))
    .text_xs()
    .text_color(gpui_kit::white())
    .child(format!("#{number}"))
}

/// What a click on a picture tile does.
pub(crate) type TileAction = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One picture waiting above the text of a message box, as a small tile: a cross takes it away. When `open` is given, a magnifier shows
/// over the picture under the pointer and a click opens it large; without it the tile only shows the picture. A conversation and the
/// window of a new one show their pictures the same way.
pub(crate) fn picture_tile(
  id_prefix: &'static str,
  path: &std::path::Path,
  number: usize,
  remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
  open: Option<TileAction>,
  cx: &App,
) -> Stateful<Div> {
  let id = SharedString::from(format!("{id_prefix}-image-{}", path.display()));
  let group = id.clone();
  let openable = open.is_some();
  div()
    .id(id)
    .group(group.clone())
    .relative()
    .size_16()
    .flex_none()
    .rounded_md()
    .overflow_hidden()
    .border_1()
    .border_color(colors(cx).border)
    .when(openable, |tile| tile.cursor_pointer())
    .child(img(path.to_path_buf()).size_full().object_fit(ObjectFit::Cover))
    .child(picture_number(number))
    // A magnifier shows over the picture under the pointer, only where a click can open it.
    .children(openable.then(|| {
      div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::black().opacity(0.4))
        .opacity(0.)
        .group_hover(group, |cover| cover.opacity(1.))
        .child(Icon::empty().path("icons/zoom-in.svg").size_5().text_color(gpui_kit::white()))
    }))
    .child(
      div().absolute().top_1().right_1().child(
        Button::new(SharedString::from(format!("{id_prefix}-image-remove-{}", path.display())))
          .xsmall()
          .rounded_md()
          .icon(gpui_kit::component::IconName::Close)
          .tooltip("Remove")
          // The cross must not also open the picture under it.
          .on_click(move |event, window, cx| {
            cx.stop_propagation();
            remove(event, window, cx);
          }),
      ),
    )
    .when_some(open, |tile, open| tile.on_click(move |event, window, cx| open(event, window, cx)))
}

/// Copies the pictures dropped on a message box into the app's folder of attachments, in the background so that a big one does not stop
/// the window. A picture that cannot be copied is kept as it is: its original file is all there is.
pub(crate) fn keep_pictures(paths: Vec<std::path::PathBuf>, cx: &App) -> Task<Vec<std::path::PathBuf>> {
  let folder = ws_storage::data_dir().join("attachments");
  cx.background_executor().spawn(async move {
    paths
      .into_iter()
      .map(|path| {
        crate::mentions::keep_picture(&path, &folder).unwrap_or_else(|error| {
          ws_activity::error("attachments", || format!("Could not keep a copy of {}: {error}", path.display()));
          path
        })
      })
      .collect()
  })
}
