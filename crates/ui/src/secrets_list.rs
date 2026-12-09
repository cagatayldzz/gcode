//! The secrets list in Settings: values and files kept in the Keychain, grouped by category, and handed to every terminal as
//! environment variables.

use crate::{
  components::soft_input,
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::Button,
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use std::path::PathBuf;
use ws_hosting::{SecretKind, Secrets};

/// The list of secrets with the form that adds one.
pub(crate) struct SecretsList {
  secrets: Secrets,
  name: Entity<InputState>,
  value: Entity<InputState>,
  category: Entity<InputState>,
  /// A file chosen to be stored instead of the typed value.
  file: Option<PathBuf>,
  /// What is wrong with the last attempt to save, shown under the form.
  error: Option<SharedString>,
  _subscriptions: Vec<Subscription>,
}

impl SecretsList {
  /// Reads the list and prepares the form. `_model` ties the list to a profile's window like the other pages.
  pub fn new(_model: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME_OF_THE_VARIABLE"));
    let value = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Value"));
    let category = cx.new(|cx| InputState::new(window, cx).placeholder("Category (optional)"));
    // Enter in the value field saves, like the account form.
    let subscription = cx.subscribe_in(&value, window, |this, _, event: &InputEvent, window, cx| {
      if let InputEvent::PressEnter { .. } = event {
        this.save(window, cx);
      }
    });
    Self { secrets: Secrets::load(&secrets_path()), name, value, category, file: None, error: None, _subscriptions: vec![subscription] }
  }

  /// Stores the typed value, or the chosen file, and clears the form. A failure is shown, not hidden.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_owned();
    let value = self.value.read(cx).value().to_string();
    let category = self.category.read(cx).value().trim().to_owned();
    let result = match &self.file {
      Some(path) => self.secrets.set_file(&name, &category, path),
      None => self.secrets.set(&name, &category, &value),
    };
    match result {
      Ok(()) => {
        self.error = None;
        self.file = None;
        self.name.update(cx, |input, cx| input.set_value("", window, cx));
        self.value.update(cx, |input, cx| input.set_value("", window, cx));
      }
      Err(error) => self.error = Some(error.into()),
    }
    cx.notify();
  }

  /// Asks for a file; it is stored under the typed name when saved, and the name is filled in from the file when empty.
  fn choose_file(&mut self, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      this
        .update(cx, |this, cx| {
          this.file = Some(path);
          cx.notify();
        })
        .ok();
    })
    .detach();
  }

  /// One row: the name, what it holds, and the buttons that move it to the typed category or delete it.
  fn row(&self, item: &ws_hosting::Secret, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (icon, detail) = match &item.kind {
      SecretKind::Text => ("icons/key-round.svg", "Value".to_string()),
      SecretKind::File { file_name } => ("icons/file.svg", format!("File: {file_name}")),
    };
    let (removed, moved) = (item.name.clone(), item.name.clone());
    h_flex()
      .id(SharedString::from(format!("secret-{}", item.name)))
      .gap_2()
      .items_center()
      .py_1()
      .child(Icon::empty().path(icon).size_4().text_color(theme.muted_foreground))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(item.name.clone()))
          .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
      )
      .child(
        Button::new(SharedString::from(format!("secret-move-{}", item.name)))
          .label("Set category")
          .small()
          .outline()
          .tooltip("Moves it to the category typed in the form")
          .on_click(cx.listener(move |this, _, _, cx| {
            let category = this.category.read(cx).value().trim().to_owned();
            if let Err(error) = this.secrets.set_category(&moved, &category) {
              this.error = Some(error.into());
            }
            cx.notify();
          })),
      )
      .child(Button::new(SharedString::from(format!("secret-remove-{}", item.name))).label("Delete").small().outline().on_click(cx.listener(
        move |this, _, _, cx| {
          this.secrets.remove(&removed);
          cx.notify();
        },
      )))
  }
}

/// Where the list is kept: the data directory, shared by every profile.
pub(crate) fn secrets_path() -> PathBuf {
  ws_storage::data_dir().join("secrets.json")
}

impl Render for SecretsList {
  /// The form, then the secrets under a heading per category.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let mut groups = self.secrets.categories();
    // Secrets without a category come last.
    groups.push(String::new());
    let sections: Vec<_> = groups
      .into_iter()
      .filter_map(|category| {
        let rows: Vec<_> = self.secrets.items.iter().filter(|item| item.category == category).cloned().collect();
        (!rows.is_empty()).then_some((category, rows))
      })
      .collect();
    let chosen = self.file.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
    v_flex()
      .gap_3()
      .child(
        Label::new("Contents stay in the macOS Keychain and are never shown again. A file reaches programs as the path of a private copy.")
          .text_size(FONT_SIZE_SM)
          .text_color(theme.muted_foreground),
      )
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().w_1_4().child(soft_input(&self.name, cx)))
          .child(div().w_1_4().child(soft_input(&self.category, cx)))
          .child(
            div()
              .flex_1()
              .when(chosen.is_none(), |cell| cell.child(soft_input(&self.value, cx).mask_toggle()))
              .when_some(chosen.clone(), |cell, name| cell.child(Label::new(format!("File: {name}")).text_color(theme.muted_foreground))),
          )
          .child(
            Button::new("secret-file")
              .label(if chosen.is_some() { "Change file…" } else { "File…" })
              .icon(Icon::empty().path("icons/file.svg"))
              .small()
              .outline()
              .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
          )
          .child(
            Button::new("secret-add")
              .label("Save")
              .icon(Icon::empty().path("icons/plus.svg"))
              .small()
              .outline()
              .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
          ),
      )
      .children(self.error.clone().map(|error| Label::new(error).text_size(FONT_SIZE_SM).text_color(theme.danger)))
      .children(sections.into_iter().map(|(category, rows)| {
        let title = if category.is_empty() { "Uncategorized".to_string() } else { category };
        v_flex().gap_1().child(Label::new(title).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).text_color(theme.muted_foreground)).child(
          v_flex().gap_1().px_2().py_1().rounded_md().border_1().border_color(palette.border).children(rows.iter().map(|item| self.row(item, cx))),
        )
      }))
      .when(self.secrets.items.is_empty(), |list| {
        list.child(Label::new("No secret is stored yet.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      })
      .child(
        Label::new("Open terminals keep the values they started with; new terminals get the changes.")
          .text_size(FONT_SIZE_SM)
          .text_color(theme.muted_foreground),
      )
  }
}
