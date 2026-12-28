//! The custom color editor: a field for each color of one appearance, a warning where text becomes hard to read, and import and
//! export of theme files.

use crate::strings::{tr, trf};
use crate::{
  components::{feedback, soft_input, Feedback},
  settings::{SettingsModel, Store},
  theme::{contrast_of, default_color, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    switch::Switch,
    v_flex, ActiveTheme as _, Colorize as _, Sizable as _, WindowExt as _,
  },
  *,
};
use ws_storage::{export_theme, import_theme, is_color, ThemeColors, THEME_TOKENS};

/// The content of the dialog.
pub(crate) struct ThemeEditor {
  settings: Entity<SettingsModel>,
  /// Which appearance is edited.
  dark: bool,
  /// One field per color, in the order of [`THEME_TOKENS`].
  fields: Vec<Entity<InputState>>,
  notice: Option<(Feedback, SharedString)>,
  /// One color picker per field, in the same order, and what keeps the two in step.
  pickers: Vec<Entity<ColorPickerState>>,
  _changes: Vec<Subscription>,
}

impl ThemeEditor {
  /// Edit the appearance that is showing.
  pub(crate) fn new(settings: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let fields: Vec<Entity<InputState>> = THEME_TOKENS.iter().map(|_| cx.new(|cx| InputState::new(window, cx).placeholder("#rrggbb"))).collect();
    let pickers: Vec<Entity<ColorPickerState>> = THEME_TOKENS.iter().map(|_| cx.new(|cx| ColorPickerState::new(window, cx))).collect();
    let mut changes = Vec::new();
    for (field, picker) in fields.iter().zip(&pickers) {
      // A picked color is written into the field, from where Apply takes it like a typed one.
      let target = field.clone();
      changes.push(cx.subscribe_in(picker, window, move |_, _, event: &ColorPickerEvent, window, cx| {
        let ColorPickerEvent::Change(Some(color)) = event else { return };
        // A theme color has no transparency, so only the six digits of the color are kept.
        let hex: String = color.to_hex().chars().take(7).collect();
        target.update(cx, |field, cx| field.set_value(hex, window, cx));
      }));
      // A color typed into the field shows in the picker once it is complete.
      let target = picker.clone();
      changes.push(cx.subscribe_in(field, window, move |_, field, event: &InputEvent, window, cx| {
        let value = field.read(cx).value().trim().to_owned();
        if matches!(event, InputEvent::Change) && is_color(&value) {
          if let Ok(color) = Hsla::parse_hex(&value) {
            target.update(cx, |picker, cx| picker.set_value(color, window, cx));
          }
        }
      }));
    }
    let mut this = Self { settings, dark: cx.theme().is_dark(), fields, pickers, notice: None, _changes: changes };
    this.fill(window, cx);
    this
  }

  /// The fields show what is set for the edited appearance; an empty one uses the built-in color.
  fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let preferences = &self.settings.read(cx).preferences;
    let (colors, palette) = (preferences.theme_colors.clone(), preferences.palette);
    let mode = if self.dark { "dark" } else { "light" };
    for ((field, picker), token) in self.fields.iter().zip(&self.pickers).zip(THEME_TOKENS) {
      // The picker shows the color in use, which is the built-in one while the field is empty.
      let shown = default_color(palette, self.dark, token, &colors);
      picker.update(cx, |picker, cx| picker.set_value(shown, window, cx));
      let value = colors.get(&format!("{mode}.{token}")).cloned().unwrap_or_default();
      field.update(cx, |field, cx| field.set_value(value, window, cx));
    }
  }

  /// Save a set of colors; the windows repaint with it.
  fn store(&mut self, colors: ThemeColors, cx: &mut Context<Self>) {
    Store(self.settings.clone()).update(cx, |preferences| preferences.theme_colors = colors);
  }

  /// Take the fields into the preferences; a value that is not a color is named and nothing is changed.
  fn apply(&mut self, cx: &mut Context<Self>) {
    let mode = if self.dark { "dark" } else { "light" };
    let mut colors = self.settings.read(cx).preferences.theme_colors.clone();
    for (field, token) in self.fields.iter().zip(THEME_TOKENS) {
      let value = field.read(cx).value().trim().to_owned();
      let key = format!("{mode}.{token}");
      if value.is_empty() {
        colors.remove(&key);
      } else if is_color(&value) {
        colors.insert(key, value);
      } else {
        self.notice = Some((Feedback::Error, trf("themeTokenWriteColor", &[&token]).into()));
        return cx.notify();
      }
    }
    self.store(colors, cx);
    self.notice = Some((Feedback::Success, tr("themeEditorApplied").into()));
    cx.notify();
  }

  /// Choose a theme file and use its colors.
  fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr("commonImport").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(file) = paths.into_iter().next() else { return };
      let read = cx
        .background_spawn(async move {
          // A theme file is a few hundred bytes.
          if std::fs::metadata(&file).map_err(|error| error.to_string())?.len() > 64 * 1024 {
            return Err(tr("themeFileTooLarge").to_string());
          }
          import_theme(&std::fs::read_to_string(&file).map_err(|error| error.to_string())?)
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| {
        match read {
          Ok(colors) => {
            this.store(colors, cx);
            this.fill(window, cx);
            this.notice = Some((Feedback::Success, tr("themeThemeImported").into()));
          }
          Err(error) => this.notice = Some((Feedback::Error, error.into())),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Write the changed colors to a file the user names.
  fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let text = export_theme(&self.settings.read(cx).preferences.theme_colors);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let selected = cx.prompt_for_new_path(&home, Some("theme.json"));
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(destination))) = selected.await else { return };
      let written = cx.background_spawn(async move { std::fs::write(destination, text) }).await;
      let _ = this.update(cx, |this, cx| {
        this.notice = Some(match written {
          Ok(()) => (Feedback::Success, tr("themeThemeSaved").into()),
          Err(error) => (Feedback::Error, trf("themeWriteThemeFailed", &[&error]).into()),
        });
        cx.notify();
      });
    })
    .detach();
  }
}

impl Render for ThemeEditor {
  /// The appearance switch, the color fields, the contrast warnings and the actions.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let preferences = &self.settings.read(cx).preferences;
    let weak: Vec<String> = contrast_of(preferences.palette, self.dark, &preferences.theme_colors)
      .into_iter()
      .filter(|(_, ratio, least)| ratio < least)
      .map(|(name, ratio, least)| trf("themeHardReadNameRatio", &[&name, &format_args!("{:.1}", ratio), &format_args!("{:.1}", least)]))
      .collect();
    let rows = self.fields.iter().zip(&self.pickers).zip(THEME_TOKENS).map(|((field, picker), token)| {
      h_flex()
        .gap_2()
        .child(ColorPicker::new(picker).small().accessibility_label(token.replace('_', " ")))
        .child(div().w_32().flex_none().child(Label::new(token.replace('_', " ")).text_size(FONT_SIZE_SM)))
        .child(div().flex_1().child(soft_input(field, cx)))
    });
    v_flex()
      .gap_2()
      .child(h_flex().gap_2().child(Label::new(tr("themeDarkAppearance"))).child(
        Switch::new("theme-editor-dark").accessibility_label(tr("themeEditorDarkTheme")).checked(self.dark).on_click(cx.listener(
          |this, value: &bool, window, cx| {
            this.dark = *value;
            this.notice = None;
            this.fill(window, cx);
            cx.notify();
          },
        )),
      ))
      .child(Label::new(tr("themeEmptyFieldUses")).text_size(FONT_SIZE_SM).text_color(muted))
      .child(v_flex().id("theme-colors").gap_1().max_h_80().overflow_y_scroll().children(rows))
      .children(weak.into_iter().map(|text| feedback(Feedback::Error, text, cx)))
      .children(self.notice.clone().map(|(kind, text)| feedback(kind, text, cx)))
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("theme-import")
              .ghost()
              .small()
              .label(tr("themeEditorImport"))
              .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
          )
          .child(
            Button::new("theme-export")
              .ghost()
              .small()
              .label(tr("themeEditorExport"))
              .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
          )
          .child(Button::new("theme-reset").ghost().small().label(tr("themeEditorResetAll")).on_click(cx.listener(|this, _, window, cx| {
            this.store(ThemeColors::new(), cx);
            this.fill(window, cx);
            this.notice = Some((Feedback::Success, tr("themeBuiltColorsBack").into()));
            cx.notify();
          })))
          .child(div().flex_1())
          .child(Button::new("theme-close").small().label(tr("commonClose")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(Button::new("theme-apply").primary().small().label(tr("commonApply")).on_click(cx.listener(|this, _, _, cx| this.apply(cx)))),
      )
  }
}
