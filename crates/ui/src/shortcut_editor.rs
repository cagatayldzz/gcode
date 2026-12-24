//! The shortcut editor: every command with its keys, a search over them, and a field to change or clear the keys of one. A change is
//! checked for form and for conflicts, then written to `keybindings.json`; the keymap is built at startup, so it applies on the next one.

use crate::strings::{tr, trf};
use crate::{
  command_label,
  components::soft_input,
  keymap_view::Keymap,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::Button,
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    v_flex, Disableable as _, Sizable as _,
  },
  *,
};
use ws_storage::{conflicts, normalize_keys, KeyEntry, KeyOverrides};

/// The command being changed and the field its keys are typed in.
struct Editing {
  action: String,
  input: Entity<InputState>,
}

/// The dialog's content.
pub(crate) struct ShortcutEditor {
  entries: Vec<KeyEntry>,
  changes: KeyOverrides,
  search: Entity<InputState>,
  editing: Option<Editing>,
  /// Why the last change was refused, or that it was saved.
  message: Option<SharedString>,
  _subscriptions: Vec<Subscription>,
}

impl ShortcutEditor {
  /// Reads the keymap the app started with and the changes made so far.
  pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let entries = cx.try_global::<Keymap>().map(|keymap| keymap.0.clone()).unwrap_or_default();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("shortcutEditorSearchCommandsOrKeys")));
    // Typing in the search field redraws the list.
    let subscription = cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify());
    Self {
      entries,
      changes: KeyOverrides::load(&KeyOverrides::default_path()),
      search,
      editing: None,
      message: None,
      _subscriptions: vec![subscription],
    }
  }

  /// Opens the field for a command, with its current keys in it.
  fn edit(&mut self, action: String, window: &mut Window, cx: &mut Context<Self>) {
    let current = self.entries.iter().find(|entry| entry.action == action).map(|entry| entry.keys.clone()).unwrap_or_default();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("shortcutEditorForExampleCmdShiftK")).default_value(current));
    let subscription = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
      if let InputEvent::PressEnter { .. } = event {
        let text = input.read(cx).value().to_string();
        this.submit(&text, cx);
      }
    });
    self._subscriptions.truncate(1);
    self._subscriptions.push(subscription);
    let focus = input.read(cx).focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    self.editing = Some(Editing { action, input });
    self.message = None;
    cx.notify();
  }

  /// Checks the typed keys and, when they are usable and free, saves them for the command being changed. Empty text clears them.
  fn submit(&mut self, text: &str, cx: &mut Context<Self>) {
    let Some(editing) = self.editing.as_ref() else { return };
    let action = editing.action.clone();
    let keys = if text.trim().is_empty() {
      String::new()
    } else {
      match normalize_keys(text) {
        Ok(keys) => keys,
        Err(message) => {
          self.message = Some(message.into());
          cx.notify();
          return;
        }
      }
    };
    // The new keys work in the places the command worked in before.
    let context = self.entries.iter().find(|entry| entry.action == action).and_then(|entry| entry.context.clone());
    let wanted = KeyEntry { action: action.clone(), keys: keys.clone(), context };
    let taken = conflicts(&self.entries, &wanted);
    if !taken.is_empty() {
      let names: Vec<String> = taken.iter().map(|entry| command_label(&entry.action)).collect();
      self.message = Some(trf("shortcutEditorKeysIsAlreadyUsedByChange", &[&keys, &(names.join(", "))]).into());
      cx.notify();
      return;
    }
    self.changes.set(&action, &keys);
    match self.changes.save(&KeyOverrides::default_path()) {
      Ok(()) => {
        self.entries.retain(|entry| entry.action != action);
        if !keys.is_empty() {
          self.entries.push(wanted);
        }
        self.editing = None;
        self.message = Some(tr("shortcutEditorSavedTheNewKeysWorkAfter").into());
      }
      Err(error) => self.message = Some(trf("shortcutEditorCouldNotSaveTheKeysError", &[&error]).into()),
    }
    cx.notify();
  }

  /// Takes a command back to its shipped keys. They return with the next start.
  fn reset(&mut self, action: &str, cx: &mut Context<Self>) {
    self.changes.reset(action);
    self.message = Some(match self.changes.save(&KeyOverrides::default_path()) {
      Ok(()) => tr("shortcutEditorTheShippedKeysReturnAfterThe").into(),
      Err(error) => trf("shortcutEditorCouldNotSaveTheKeysError", &[&error]).into(),
    });
    cx.notify();
  }
}

impl Render for ShortcutEditor {
  /// The search field, the matching commands and the field of the one being changed.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let query = self.search.read(cx).value().to_lowercase();
    // One row per command; a command bound in several places shows each key.
    let mut commands: Vec<(String, Vec<&KeyEntry>)> = Vec::new();
    for entry in &self.entries {
      match commands.iter_mut().find(|(action, _)| *action == entry.action) {
        Some((_, keys)) => keys.push(entry),
        None => commands.push((entry.action.clone(), vec![entry])),
      }
    }
    // A command the user unbound stays listed, so its keys can be set again.
    for change in self.changes.entries.iter().filter(|change| change.keys.is_empty()) {
      if !commands.iter().any(|(action, _)| *action == change.action) {
        commands.push((change.action.clone(), Vec::new()));
      }
    }
    commands.sort_by_key(|(action, _)| command_label(action));
    let rows = commands
      .into_iter()
      .filter(|(action, keys)| {
        query.is_empty() || command_label(action).to_lowercase().contains(&query) || keys.iter().any(|entry| entry.keys.contains(&query))
      })
      .map(|(action, keys)| {
        let shown = if keys.is_empty() {
          tr("shortcutEditorNoKeys").to_string()
        } else {
          keys.iter().map(|entry| entry.keys.clone()).collect::<Vec<_>>().join(" · ")
        };
        let place = keys.iter().filter_map(|entry| entry.context.clone()).next().map(|context| format!(" ({context})")).unwrap_or_default();
        let changed = self.changes.get(&action).is_some();
        let (edit_action, reset_action) = (action.clone(), action.clone());
        let editing_this = self.editing.as_ref().filter(|editing| editing.action == action).map(|editing| editing.input.clone());
        v_flex()
          .id(SharedString::from(format!("shortcut-{action}")))
          .gap_1()
          .py_1()
          .child(
            h_flex()
              .gap_2()
              .justify_between()
              .child(
                v_flex()
                  .min_w_0()
                  .child(Label::new(command_label(&action)))
                  .child(Label::new(format!("{shown}{place}")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
              )
              .child(
                h_flex()
                  .gap_1()
                  .child(
                    Button::new(SharedString::from(format!("change-{action}")))
                      .small()
                      .label(tr("shortcutEditorChange"))
                      .on_click(cx.listener(move |this, _, window, cx| this.edit(edit_action.clone(), window, cx))),
                  )
                  .child(
                    Button::new(SharedString::from(format!("reset-{action}")))
                      .small()
                      .label(tr("commonReset"))
                      .disabled(!changed)
                      .on_click(cx.listener(move |this, _, _, cx| this.reset(&reset_action, cx))),
                  ),
              ),
          )
          .children(editing_this.map(|input| soft_input(&input, cx)))
      });
    v_flex()
      .gap_2()
      .child(soft_input(&self.search, cx))
      .children(self.message.clone().map(|message| crate::components::feedback(crate::components::Feedback::Info, message, cx)))
      .child(div().id("shortcut-list").max_h_96().overflow_y_scroll().child(v_flex().children(rows)))
  }
}
