//! The message box that conversations and the window of a new conversation share: a soft card with the text, the attach button at
//! the left, and the model with its reasoning, the send button at the right. The model button opens a card with the models, how hard
//! they may think and how much they may do without asking.

use crate::{
  assistants::Choice,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Textarea, TextareaState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    popover::Popover,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;

/// Which of the three lists a pick belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
  Model,
  Effort,
  Mode,
}

/// What the card of choices shows: the lists of the assistant and what is chosen in each. `None` is the assistant's own default.
#[derive(Clone)]
pub(crate) struct Options {
  pub models: Vec<Choice>,
  pub efforts: Vec<Choice>,
  pub modes: Vec<Choice>,
  pub model: Option<String>,
  pub effort: Option<String>,
  pub mode: Option<String>,
  /// The name the assistant reports for its model, shown while none is chosen.
  pub reported: String,
  /// Nothing can be changed while the assistant is at work.
  pub locked: bool,
  /// The assistant's logo, as an asset path.
  pub icon: Option<String>,
}

/// The callback that applies a pick; `None` goes back to the default.
pub(crate) type OnPick = Rc<dyn Fn(Pick, Option<String>, &mut Window, &mut App)>;

/// The label of the model button: the model, then how hard it thinks, in a lighter color.
fn model_label(options: &Options, cx: &App) -> impl IntoElement {
  let muted = cx.theme().muted_foreground;
  let model = options.model.clone().filter(|name| !name.is_empty()).or_else(|| (!options.reported.is_empty()).then(|| options.reported.clone()));
  h_flex()
    .gap_1()
    .items_center()
    .child(Label::new(model.unwrap_or_else(|| "Default model".to_string())))
    .children(options.effort.clone().map(|effort| Label::new(effort).text_color(muted)))
}

/// The colored icon of a model row: each family of models has its own mark and color, and the default is a plain spark.
fn model_mark(name: &str, cx: &App) -> AnyElement {
  let theme = cx.theme();
  let (icon, color) = match name.to_lowercase().as_str() {
    "fable" => ("icons/flame.svg", theme.warning),
    "opus" => ("icons/brain.svg", theme.primary),
    "sonnet" => ("icons/zap.svg", theme.success),
    "haiku" => ("icons/feather.svg", theme.muted_foreground),
    _ => ("icons/sparkles.svg", theme.muted_foreground),
  };
  Icon::empty().path(icon).size_4().flex_none().text_color(color).into_any_element()
}

/// The mark of a reasoning row: a dot that warms up as the model thinks harder.
fn effort_mark(name: &str, cx: &App) -> AnyElement {
  let theme = cx.theme();
  let color = match name.to_lowercase().as_str() {
    "low" => theme.success,
    "medium" => theme.primary,
    "high" => theme.warning,
    "extra high" | "max" => theme.danger,
    _ => theme.muted_foreground,
  };
  div().size_4().flex().flex_none().items_center().justify_center().child(div().size_2().rounded_full().bg(color)).into_any_element()
}

/// The icon of a permission button: how much the assistant may do, from asking first to doing everything.
fn mode_icon(name: &str) -> &'static str {
  match name.to_lowercase().as_str() {
    "ask" => "icons/hand.svg",
    "auto" => "icons/zap.svg",
    "accept edits" => "icons/pencil.svg",
    "plan" => "icons/list-checks.svg",
    "full" => "icons/lock-open.svg",
    _ => "icons/shield-check.svg",
  }
}

/// One row of a list: its mark, its name and a check when chosen.
fn row(
  id: SharedString,
  mark: AnyElement,
  name: String,
  checked: bool,
  on_click: impl Fn(&mut Window, &mut App) + 'static,
  cx: &App,
) -> Stateful<Div> {
  let palette = colors(cx);
  h_flex()
    .id(id)
    .h_7()
    .px_2()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    // The chosen row is filled; the others light up under the pointer.
    .when(checked, |row| row.bg(palette.selected))
    .when(!checked, |row| row.hover(|row| row.bg(palette.hover)))
    .child(mark)
    .child(div().flex_1().min_w_0().truncate().child(name))
    .children(checked.then(|| Icon::empty().path("icons/check.svg").size_3p5().text_color(cx.theme().foreground)))
    .on_click(move |_, window, cx| on_click(window, cx))
}

/// The card: models at the left, reasoning at the right, and below them how much the assistant may do without asking.
pub(crate) fn options_card(options: &Options, on_pick: OnPick, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let heading =
    |title: &'static str| div().px_2().h_7().flex().items_center().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(title);
  let list = |which: Pick, name: &'static str, choices: &[Choice], chosen: &Option<String>, mark: fn(&str, &App) -> AnyElement| {
    let mut rows: Vec<AnyElement> = Vec::new();
    // "Default" leaves the choice to the assistant.
    let default = {
      let on_pick = on_pick.clone();
      row(
        SharedString::from(format!("pick-{name}-default")),
        mark("default", cx),
        "Default".into(),
        chosen.is_none(),
        move |window, cx| on_pick(which, None, window, cx),
        cx,
      )
    };
    rows.push(default.into_any_element());
    for choice in choices {
      let (on_pick, value) = (on_pick.clone(), choice.name.clone());
      rows.push(
        row(
          SharedString::from(format!("pick-{name}-{}", choice.name)),
          mark(&choice.name, cx),
          choice.name.clone(),
          chosen.as_ref() == Some(&choice.name),
          move |window, cx| on_pick(which, Some(value.clone()), window, cx),
          cx,
        )
        .into_any_element(),
      );
    }
    v_flex().gap_0p5().children(rows)
  };
  let models =
    v_flex().flex_1().min_w_0().p_1().child(heading("Model")).child(list(Pick::Model, "model", &options.models, &options.model, model_mark));
  let efforts = (!options.efforts.is_empty()).then(|| {
    v_flex().w_40().flex_none().p_1().border_l_1().border_color(palette.border).child(heading("Reasoning")).child(list(
      Pick::Effort,
      "effort",
      &options.efforts,
      &options.effort,
      effort_mark,
    ))
  });
  let modes = (!options.modes.is_empty()).then(|| {
    // The permissions are one segmented control under a heading of their own.
    v_flex().p_1().border_t_1().border_color(palette.border).child(heading("Permissions")).child(
      h_flex().mx_1().mb_1().p_0p5().gap_0p5().flex_wrap().items_center().rounded_md().bg(palette.surface_alt).children(
        std::iter::once(None).chain(options.modes.iter().map(|mode| Some(mode.name.clone()))).map(|name| {
          let on_pick = on_pick.clone();
          let value = name.clone();
          Button::new(SharedString::from(format!("pick-mode-{}", name.clone().unwrap_or_default())))
            .ghost()
            .xsmall()
            .selected(options.mode == name)
            .icon(Icon::empty().path(mode_icon(name.as_deref().unwrap_or("default"))).size_3p5())
            .label(name.unwrap_or_else(|| "Default".to_string()))
            .on_click(move |_, window, cx| on_pick(Pick::Mode, value.clone(), window, cx))
        }),
      ),
    )
  });
  v_flex().w(rems(28.)).text_size(FONT_SIZE_SM).child(h_flex().items_start().child(models).children(efforts)).children(modes)
}

/// The button with the model and its reasoning, opening the card of choices. Without any list to choose from it is not drawn.
pub(crate) fn options_button(
  id: &'static str,
  options: Options,
  open: bool,
  on_open: impl Fn(bool, &mut Window, &mut App) + 'static,
  content: impl Fn(&mut Window, &mut App) -> Div + 'static,
  cx: &App,
) -> Option<AnyElement> {
  if options.models.is_empty() && options.efforts.is_empty() && options.modes.is_empty() {
    return None;
  }
  // The assistant's own logo, in its accent color; a generic mark when it has none.
  let spark = Icon::empty().path(options.icon.clone().unwrap_or_else(|| "icons/sparkles.svg".to_string())).size_4().text_color(cx.theme().warning);
  let trigger = Button::new(id)
    .cursor_pointer()
    .ghost()
    .small()
    .disabled(options.locked)
    .child(h_flex().gap_1p5().items_center().child(spark).child(model_label(&options, cx)));
  Some(
    Popover::new(SharedString::from(format!("{id}-popover")))
      .anchor(Anchor::BottomRight)
      .p_0()
      .rounded_lg()
      .open(open)
      .on_open_change(move |open, window, cx| on_open(*open, window, cx))
      .trigger(trigger)
      .content(move |_, window, cx| content(window, cx))
      .into_any_element(),
  )
}

/// The attach button: a paperclip that offers files or a folder.
pub(crate) fn attach_button(id: &'static str, on_pick: impl Fn(bool, &mut Window, &mut App) + 'static, cx: &App) -> impl IntoElement {
  let on_pick = Rc::new(on_pick);
  let muted = cx.theme().muted_foreground;
  Button::new(id)
    .cursor_pointer()
    .ghost()
    .small()
    .icon(Icon::empty().path("icons/paperclip.svg").text_color(muted))
    .tooltip("Attach files or a folder")
    .dropdown_menu_with_anchor(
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

/// The card around the field: the text above, and below it `left` and `right` in one row. A faint frame keeps it light on the page.
pub(crate) fn message_card(input: &Entity<TextareaState>, left: impl IntoElement, right: impl IntoElement, cx: &App) -> Div {
  message_card_with(None, input, left, right, cx)
}

/// The same card with a row of attached pictures above the text, when there are any.
pub(crate) fn message_card_with(
  top: Option<AnyElement>,
  input: &Entity<TextareaState>,
  left: impl IntoElement,
  right: impl IntoElement,
  cx: &App,
) -> Div {
  let palette = colors(cx);
  v_flex()
    .w_full()
    .p_2()
    .gap_1()
    .rounded_xl()
    .border_1()
    .border_color(palette.border)
    .bg(cx.theme().background)
    .children(top)
    .child(Textarea::new(input).h(rems(4.)).appearance(false))
    .child(h_flex().gap_1().items_center().child(left).child(div().flex_1()).child(right))
}

/// The round send button of the message box, the same in a conversation and in the window of a new one: gray but filled while there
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
    .size_8()
    .rounded_full()
    .when(written, |button| button.primary())
    .when(!written, |button| button.ghost().bg(crate::theme::raised(colors(cx).hover, cx)))
    .icon(Icon::empty().path("icons/arrow-up.svg"))
    .tooltip(tooltip)
    .on_click(on_click)
}
