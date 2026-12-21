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
    input::{InputState, Textarea, TextareaState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    popover::Popover,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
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
  /// The field that filters the models while the card is open.
  pub search: Entity<InputState>,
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

/// One row of a list: its mark, its name, an optional hint (a shortcut, or "Default") and a check when chosen.
fn row(
  id: SharedString,
  mark: AnyElement,
  name: String,
  hint: Option<SharedString>,
  checked: bool,
  on_click: impl Fn(&mut Window, &mut App) + 'static,
  cx: &App,
) -> Stateful<Div> {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  h_flex()
    .id(id)
    .h_8()
    .px_2()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    // The pointer fills the row it is on, as the one that is chosen.
    .hover(|row| row.bg(palette.hover))
    .child(mark)
    .child(div().flex_1().min_w_0().truncate().child(name))
    .children(checked.then(|| Icon::empty().path("icons/check.svg").size_3p5().text_color(cx.theme().foreground)))
    .children(
      hint.map(|hint| {
        div().flex_none().px_1p5().rounded_sm().text_xs().text_color(muted).bg(crate::theme::raised(palette.surface_alt, cx)).child(hint)
      }),
    )
    .on_click(move |_, window, cx| on_click(window, cx))
}

/// The most models that get a ⌘ number: ⌘1 to ⌘9.
const SHORTCUT_MODELS: usize = 9;

/// The card: a search field over the models at the left, reasoning at the right, and below them how much the assistant may do without
/// asking. ⌘ and a number choose the model with that number.
pub(crate) fn options_card(options: &Options, on_pick: OnPick, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let query = options.search.read(cx).value().trim().to_lowercase();
  // The assistant's own logo marks every model; without one each family has its own mark.
  let mark = |name: &str| match &options.icon {
    Some(icon) => Icon::empty().path(icon.clone()).size_4().flex_none().text_color(cx.theme().warning).into_any_element(),
    None => model_mark(name, cx),
  };
  // The models that the search leaves, numbered in the order shown.
  let shown: Vec<&Choice> = options.models.iter().filter(|choice| query.is_empty() || choice.name.to_lowercase().contains(&query)).collect();
  let mut rows: Vec<AnyElement> = Vec::new();
  // "Default" leaves the choice to the assistant; it stays while the search is empty or asks for it.
  if query.is_empty() || "default".contains(&query) {
    let on_pick = on_pick.clone();
    rows.push(
      row(
        SharedString::from("pick-model-default"),
        mark("default"),
        "Default".into(),
        None,
        options.model.is_none(),
        move |window, cx| on_pick(Pick::Model, None, window, cx),
        cx,
      )
      .into_any_element(),
    );
  }
  for (at, choice) in shown.iter().enumerate() {
    let (on_pick, value) = (on_pick.clone(), choice.name.clone());
    rows.push(
      row(
        SharedString::from(format!("pick-model-{}", choice.name)),
        mark(&choice.name),
        choice.name.clone(),
        (at < SHORTCUT_MODELS).then(|| SharedString::from(format!("⌘{}", at + 1))),
        options.model.as_ref() == Some(&choice.name),
        move |window, cx| on_pick(Pick::Model, Some(value.clone()), window, cx),
        cx,
      )
      .into_any_element(),
    );
  }
  if rows.is_empty() {
    rows.push(div().h_8().px_2().flex().items_center().text_color(muted).child("No matching models").into_any_element());
  }
  let search =
    div().px_1().pb_2().child(crate::components::soft_input(&options.search, cx).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted)));
  let models = v_flex()
    .flex_1()
    .min_w_0()
    .p_2()
    .child(search)
    .child(div().id("pick-model-list").max_h(rems(18.)).overflow_y_scroll().child(v_flex().gap_0p5().children(rows)));
  // Reasoning: its own heading with the model it applies to, then the levels; "Default" leaves it to the assistant.
  let efforts = (!options.efforts.is_empty()).then(|| {
    let model = options.model.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| options.reported.clone());
    let level = |name: Option<String>| {
      let on_pick = on_pick.clone();
      let value = name.clone();
      let checked = options.effort == name;
      let label = name.clone().unwrap_or_else(|| "Default".to_string());
      h_flex()
        .id(SharedString::from(format!("pick-effort-{}", name.unwrap_or_default())))
        .h_8()
        .px_2()
        .gap_2()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .when(checked, |row| row.bg(palette.selected))
        .when(!checked, |row| row.hover(|row| row.bg(palette.hover)))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .children(checked.then(|| Icon::empty().path("icons/check.svg").size_3p5().text_color(cx.theme().foreground)))
        .on_click(move |_, window, cx| on_pick(Pick::Effort, value.clone(), window, cx))
    };
    v_flex()
      .w_48()
      .flex_none()
      .p_2()
      .border_l_1()
      .border_color(palette.border)
      .child(
        h_flex()
          .h_8()
          .px_2()
          .gap_2()
          .items_center()
          .justify_between()
          .text_color(muted)
          .child(div().font_weight(FontWeight::SEMIBOLD).child("Reasoning"))
          .child(div().min_w_0().truncate().text_xs().child(model)),
      )
      .child(v_flex().gap_0p5().children(std::iter::once(None).chain(options.efforts.iter().map(|effort| Some(effort.name.clone()))).map(level)))
  });
  // The permissions are one button at the bottom right that opens the list of them.
  let modes = (!options.modes.is_empty()).then(|| {
    let current = options.mode.clone();
    let names: Vec<Option<String>> = std::iter::once(None).chain(options.modes.iter().map(|mode| Some(mode.name.clone()))).collect();
    let on_pick = on_pick.clone();
    let label = current.clone().unwrap_or_else(|| "Default".to_string());
    h_flex().flex_none().px_3().py_2().border_t_1().border_color(palette.border).justify_end().child(
      Button::new("pick-mode-button")
        .ghost()
        .small()
        .cursor_pointer()
        .icon(Icon::empty().path(mode_icon(current.as_deref().unwrap_or("default"))).size_3p5().text_color(muted))
        .label(label)
        .text_color(muted)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
          menu = menu.label("Permissions");
          for name in &names {
            let (on_pick, value) = (on_pick.clone(), name.clone());
            menu = menu.item(
              PopupMenuItem::new(name.clone().unwrap_or_else(|| "Default".to_string()))
                .icon(Icon::empty().path(mode_icon(name.as_deref().unwrap_or("default"))))
                .checked(current == *name)
                .on_click(move |_, window, cx| on_pick(Pick::Mode, value.clone(), window, cx)),
            );
          }
          menu
        }),
    )
  });
  // ⌘ and a number choose the model that carries it, wherever the keyboard is in the card.
  let numbered: Vec<String> = shown.iter().take(SHORTCUT_MODELS).map(|choice| choice.name.clone()).collect();
  let on_number = on_pick.clone();
  v_flex()
    .w(rems(36.))
    .text_size(FONT_SIZE_SM)
    .on_key_down(move |event, window, cx| {
      if !event.keystroke.modifiers.platform {
        return;
      }
      let Some(number) = event.keystroke.key.parse::<usize>().ok().filter(|number| (1..=SHORTCUT_MODELS).contains(number)) else { return };
      if let Some(name) = numbered.get(number - 1) {
        on_number(Pick::Model, Some(name.clone()), window, cx);
        cx.stop_propagation();
      }
    })
    .child(h_flex().items_start().child(models).children(efforts))
    .children(modes)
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
  let search = options.search.clone();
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
      .on_open_change(move |open, window, cx| {
        // Opening starts from an empty search with the keyboard in it, so that typing narrows the models at once.
        if *open {
          search.update(cx, |input, cx| input.set_value("", window, cx));
          let field = search.clone();
          window.defer(cx, move |window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
        }
        on_open(*open, window, cx)
      })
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

/// The card around the field: the text above, with a row of attached pictures over it when there are any, and below it `left` and
/// `right` in one row. A faint frame keeps it light on the page.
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

/// What a click on a picture tile does.
pub(crate) type TileAction = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One picture waiting above the text of a message box, as a small tile: a cross takes it away. When `open` is given, a magnifier shows
/// over the picture under the pointer and a click opens it large; without it the tile only shows the picture. A conversation and the
/// window of a new one show their pictures the same way.
pub(crate) fn picture_tile(
  id_prefix: &'static str,
  path: &std::path::Path,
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
    .rounded_lg()
    .overflow_hidden()
    .border_1()
    .border_color(colors(cx).border)
    .when(openable, |tile| tile.cursor_pointer())
    .child(img(path.to_path_buf()).size_full().object_fit(ObjectFit::Cover))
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
          .rounded_full()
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
          eprintln!("Could not keep a copy of {}: {error}", path.display());
          path
        })
      })
      .collect()
  })
}
