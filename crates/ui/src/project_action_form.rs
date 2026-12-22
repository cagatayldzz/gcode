//! The dialog that adds or changes a project's action: its icon and name, and the command, typed or picked from the scripts the
//! project already has.

use crate::{
  components::{segmented, PickSegment, Segment},
  theme::FONT_SIZE_SM,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputState, TextareaState},
    label::Label,
    popover::Popover,
    select::{Select, SelectEvent, SelectState},
    v_flex, ActiveTheme as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
  },
  prelude::*,
  *,
};
use std::rc::Rc;
use ws_storage::ProjectAction;

/// The icons an action can have, with the name each is offered under.
pub(crate) const ACTION_ICONS: [(&str, &str); 6] =
  [("play", "Play"), ("flask-conical", "Test"), ("list-checks", "Lint"), ("wrench", "Configure"), ("hammer", "Build"), ("bug", "Debug")];

/// The asset path of an action's icon; an unknown name shows as the play mark.
pub(crate) fn action_icon(name: &str) -> SharedString {
  let known = ACTION_ICONS.iter().any(|(icon, _)| *icon == name);
  format!("icons/{}.svg", if known { name } else { "play" }).into()
}

/// The action as filled in, to be saved.
pub(crate) struct ActionSaved(pub ProjectAction);

/// The fields of the dialog.
pub(crate) struct ActionForm {
  name: Entity<InputState>,
  command: Entity<TextareaState>,
  icon: String,
  icons_open: bool,
  /// Where the action's terminal opens: the panel at the right, or else the drawer.
  right: bool,
  /// The project's scripts as names and command lines, and the box that picks one.
  scripts: Vec<(String, String)>,
  script: Entity<SelectState<Vec<SharedString>>>,
  _picked: Subscription,
}

impl EventEmitter<ActionSaved> for ActionForm {}

impl ActionForm {
  /// A form holding `action` (an empty one adds), offering `scripts` to choose a command from.
  pub fn new(action: ProjectAction, scripts: Vec<(String, String)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Test").default_value(action.name.clone()));
    let command = cx.new(|cx| TextareaState::new(window, cx).rows(3).placeholder("bun test").default_value(action.command.clone()));
    let choices: Vec<SharedString> = scripts.iter().map(|(name, command)| format!("{name} · {command}").into()).collect();
    let script = cx.new(|cx| SelectState::new(choices, None, window, cx));
    // Picking a script writes its command, which can still be changed; an unnamed action takes the script's name too.
    let picked = cx.subscribe_in(&script, window, |this, script, _: &SelectEvent<Vec<SharedString>>, window, cx| {
      let Some((name, command)) = script.read(cx).selected_index(cx).and_then(|index| this.scripts.get(index.row)).cloned() else { return };
      this.command.update(cx, |input, cx| input.set_value(command, window, cx));
      if this.name.read(cx).value().trim().is_empty() {
        this.name.update(cx, |input, cx| input.set_value(name, window, cx));
      }
      cx.notify();
    });
    Self { name, command, icon: action.icon, icons_open: false, right: action.right, scripts, script, _picked: picked }
  }

  /// Hands the filled form over and closes the dialog; a name and a command are needed.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_string();
    let command = self.command.read(cx).value().trim().to_string();
    if name.is_empty() || command.is_empty() {
      window.push_notification(crate::failure("An action needs a name and a command."), cx);
      return;
    }
    cx.emit(ActionSaved(ProjectAction { name, icon: self.icon.clone(), command, right: self.right }));
    window.close_dialog(cx);
  }

  /// The choice between the drawer under the conversation and the panel at the right.
  fn place_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let form = cx.entity();
    let segments = vec![Segment { label: "Bottom", icon: "icons/panel-bottom.svg" }, Segment { label: "Right", icon: "icons/panel-right.svg" }];
    let pick: PickSegment = Rc::new(move |position, cx| {
      form.update(cx, |form, cx| {
        form.right = position == 1;
        cx.notify();
      })
    });
    segmented("action-place", segments, usize::from(self.right), pick, cx)
  }

  /// The button showing the chosen icon, which opens the choice of icons.
  fn icon_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let form = cx.entity();
    let chosen = self.icon.clone();
    Popover::new("action-icon")
      .trigger(Button::new("action-icon-trigger").outline().icon(Icon::empty().path(action_icon(&chosen))).tooltip("Icon"))
      .open(self.icons_open)
      .on_open_change(cx.listener(|this, open: &bool, _, cx| {
        this.icons_open = *open;
        cx.notify();
      }))
      .content(move |_, _, _| {
        let tiles = ACTION_ICONS.map(|(icon, label)| {
          let form = form.clone();
          Button::new(SharedString::from(format!("action-icon-{icon}")))
            .ghost()
            .h_16()
            .w_20()
            .selected(chosen == icon || (chosen.is_empty() && icon == "play"))
            .child(v_flex().items_center().gap_1().child(Icon::empty().path(action_icon(icon)).size_4()).child(Label::new(label).text_xs()))
            .on_click(move |_, _, cx| {
              form.update(cx, |form, cx| {
                form.icon = icon.to_string();
                form.icons_open = false;
                cx.notify();
              })
            })
        });
        h_flex().w_64().flex_wrap().gap_1().children(tiles)
      })
  }
}

impl Render for ActionForm {
  /// The name with its icon, the command and the buttons.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let field = |title: &'static str| v_flex().gap_1().child(Label::new(title).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD));
    let note = |text: &'static str| Label::new(text).text_size(FONT_SIZE_SM).text_color(muted);
    v_flex()
      .gap_3()
      .child(note("A command of this project, run from the card beside a conversation."))
      .child(
        field("Name").child(h_flex().gap_2().child(self.icon_picker(cx)).child(div().flex_1().child(crate::components::soft_input(&self.name, cx)))),
      )
      .child(
        field("Command")
          .child(Select::new(&self.script).placeholder("Choose from the project's scripts…").disabled(self.scripts.is_empty()))
          .child(crate::components::soft_textarea(&self.command, cx)),
      )
      .child(field("Open in").child(self.place_picker(cx)))
      .child(
        h_flex()
          .justify_end()
          .gap_2()
          .child(Button::new("action-cancel").small().outline().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
          .child(
            Button::new("action-save").small().primary().label("Save action").on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
          ),
      )
  }
}
