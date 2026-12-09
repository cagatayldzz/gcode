//! The secrets list in Settings: values and files kept in the Keychain, grouped by category, and handed to every terminal as
//! environment variables.

use crate::{
  components::{soft_input, CenteredModal as _},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{collections::HashSet, path::PathBuf};
use ws_hosting::{SecretKind, Secrets};

/// The list of secrets: a search field, a form that adds one, and the secrets grouped by category.
pub(crate) struct SecretsList {
  secrets: Secrets,
  /// Narrows the list to the names that contain the typed text.
  filter: Entity<InputState>,
  name: Entity<InputState>,
  value: Entity<InputState>,
  category: Entity<InputState>,
  /// The category typed for a secret that is being moved to a new one.
  move_input: Entity<InputState>,
  /// The secret whose new category is being typed in its row.
  moving: Option<String>,
  /// Whether the form that adds a secret is open.
  adding: bool,
  /// A file chosen to be stored instead of the typed value.
  file: Option<PathBuf>,
  /// The categories folded away; folding is only for the current session.
  collapsed: HashSet<String>,
  /// What is wrong with the last attempt to save, shown under the form.
  error: Option<SharedString>,
  _subscriptions: Vec<Subscription>,
}

impl SecretsList {
  /// Reads the list and prepares the form. `_model` ties the list to a profile's window like the other pages.
  pub fn new(_model: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter secrets"));
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME_OF_THE_VARIABLE"));
    let value = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Value"));
    let category = cx.new(|cx| InputState::new(window, cx).placeholder("Category (optional)"));
    let move_input = cx.new(|cx| InputState::new(window, cx).placeholder("New category"));
    let secrets = Secrets::load(&secrets_path());
    // Typing in the filter redraws the list; Enter in the value field saves, like the account form.
    let on_filter = cx.subscribe_in(&filter, window, |_, _, event: &InputEvent, _, cx| {
      if let InputEvent::Change = event {
        cx.notify();
      }
    });
    let on_value = cx.subscribe_in(&value, window, |this, _, event: &InputEvent, window, cx| {
      if let InputEvent::PressEnter { .. } = event {
        this.save(window, cx);
      }
    });
    // Enter in a row's category field moves the secret there.
    let on_move = cx.subscribe_in(&move_input, window, |this, input, event: &InputEvent, _, cx| {
      if let InputEvent::PressEnter { .. } = event {
        if let Some(name) = this.moving.take() {
          let typed = input.read(cx).value().trim().to_owned();
          this.move_to(&name, &typed, cx);
        }
      }
    });
    // With nothing stored yet the form is the only useful thing, so it starts open.
    let adding = secrets.items.is_empty();
    Self {
      secrets,
      filter,
      name,
      value,
      category,
      move_input,
      moving: None,
      adding,
      file: None,
      collapsed: HashSet::new(),
      error: None,
      _subscriptions: vec![on_filter, on_value, on_move],
    }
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
        // The category stays so that several secrets of one group can be added in a row; the new group is shown unfolded.
        self.collapsed.remove(&category);
      }
      Err(error) => self.error = Some(error.into()),
    }
    cx.notify();
  }

  /// Asks for a file; it is stored under the typed name when saved.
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

  /// Moves a secret to `category` (empty for none) and shows a failure to save.
  fn move_to(&mut self, name: &str, category: &str, cx: &mut Context<Self>) {
    self.error = self.secrets.set_category(name, category).err().map(Into::into);
    self.collapsed.remove(category);
    cx.notify();
  }

  /// Opens the field in a row to type the name of a new category for `name`.
  fn start_moving(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    self.moving = Some(name);
    self.move_input.update(cx, |input, cx| {
      input.set_value("", window, cx);
      input.focus(window, cx);
    });
    cx.notify();
  }

  /// Asks in a modal before deleting a secret, so a stray click never removes one.
  fn confirm_delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let (title, list) = (SharedString::from(format!("Delete {name}?")), cx.entity());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, name) = (list.clone(), name.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description("Its value is removed from the Keychain. Open terminals keep the values they started with.")
        .width(px(430.))
        .confirm()
        .ok_text("Delete")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, _, cx| {
          // Only the confirmed press removes the secret.
          list.update(cx, |this, cx| {
            this.secrets.remove(&name);
            cx.notify();
          });
          true
        })
    });
  }

  /// The form that adds a secret: name, category with a menu of the existing ones, value or file.
  fn form(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let chosen = self.file.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
    let (categories, list) = (self.secrets.categories(), cx.entity());
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(
        h_flex().gap_2().items_center().child(div().flex_1().child(soft_input(&self.name, cx))).child(
          div().flex_1().child(
            soft_input(&self.category, cx).suffix(
              Button::new("secret-category-pick")
                .ghost()
                .xsmall()
                .icon(Icon::empty().path("icons/chevron-down.svg"))
                .tooltip("Pick an existing category")
                .dropdown_menu(move |menu, _, _| {
                  let mut menu = menu;
                  for category in &categories {
                    let (list, category) = (list.clone(), category.clone());
                    menu = menu.item(PopupMenuItem::new(category.clone()).on_click(move |_, window, cx| {
                      list.update(cx, |this, cx| this.category.update(cx, |input, cx| input.set_value(category.clone(), window, cx)))
                    }));
                  }
                  menu
                }),
            ),
          ),
        ),
      )
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(
            div()
              .flex_1()
              .when(chosen.is_none(), |cell| cell.child(soft_input(&self.value, cx).mask_toggle()))
              .when_some(chosen.clone(), |cell, name| cell.child(Label::new(format!("File: {name}")).text_color(theme.muted_foreground))),
          )
          .child(
            Button::new("secret-file")
              .label(if chosen.is_some() { "Change file…" } else { "Use a file…" })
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
  }

  /// One row: the icon, the name and what it holds, the category menu and the delete button.
  fn row(&self, item: &ws_hosting::Secret, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (icon, detail) = match &item.kind {
      SecretKind::Text => ("icons/key-round.svg", "Value".to_string()),
      SecretKind::File { file_name } => ("icons/file.svg", format!("File: {file_name}")),
    };
    let (removed, moved, started) = (item.name.clone(), item.name.clone(), item.name.clone());
    let (categories, current, list) = (self.secrets.categories(), item.category.clone(), cx.entity());
    let moving = self.moving.as_deref() == Some(item.name.as_str());
    let current_label = if current.is_empty() { SharedString::from("No category") } else { SharedString::from(current.clone()) };
    h_flex()
      .id(SharedString::from(format!("secret-{}", item.name)))
      .gap_2()
      .items_center()
      .px_2()
      .py_1()
      .rounded_md()
      .hover(|row| row.bg(theme.muted))
      .child(Icon::empty().path(icon).size_4().text_color(theme.muted_foreground))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(item.name.clone()))
          .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
      )
      .child(if moving {
        // The row's own field for a category that does not exist yet.
        div().w_40().flex_none().child(soft_input(&self.move_input, cx)).into_any_element()
      } else {
        div()
          .w_40()
          .flex_none()
          .child(
            Button::new(SharedString::from(format!("secret-move-{}", item.name)))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/folder-input.svg"))
              .label(current_label)
              .tooltip("Move to a category")
              .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for category in &categories {
                  let (list, name, target) = (list.clone(), moved.clone(), category.clone());
                  menu = menu.item(
                    PopupMenuItem::new(category.clone())
                      .checked(*category == current)
                      .on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, &target, cx))),
                  );
                }
                if !categories.is_empty() {
                  menu = menu.separator();
                }
                let (list_new, name_new) = (list.clone(), started.clone());
                menu = menu.item(
                  PopupMenuItem::new("New category…")
                    .on_click(move |_, window, cx| list_new.update(cx, |this, cx| this.start_moving(name_new.clone(), window, cx))),
                );
                if !current.is_empty() {
                  let (list, name) = (list.clone(), moved.clone());
                  menu =
                    menu.item(PopupMenuItem::new("No category").on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, "", cx))));
                }
                menu
              }),
          )
          .into_any_element()
      })
      .child(
        Button::new(SharedString::from(format!("secret-remove-{}", item.name)))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/trash.svg"))
          .tooltip("Delete")
          .on_click(cx.listener(move |this, _, window, cx| this.confirm_delete(removed.clone(), window, cx))),
      )
  }

  /// The title row of a category: a fold toggle, the name and how many secrets it holds.
  fn group_header(&self, category: &str, count: usize, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let folded = self.collapsed.contains(category);
    let title = if category.is_empty() { "No category".to_string() } else { category.to_owned() };
    let key = category.to_owned();
    h_flex()
      .id(SharedString::from(format!("secret-group-{category}")))
      .gap_1()
      .items_center()
      .px_1()
      .cursor_pointer()
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.collapsed.remove(&key) {
          this.collapsed.insert(key.clone());
        }
        cx.notify();
      }))
      .child(
        Icon::empty().path(if folded { "icons/chevron-right.svg" } else { "icons/chevron-down.svg" }).size_4().text_color(theme.muted_foreground),
      )
      .child(Label::new(title).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).text_color(theme.muted_foreground))
      .child(Label::new(count.to_string()).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
  }
}

/// Where the list is kept: the data directory, shared by every profile.
pub(crate) fn secrets_path() -> PathBuf {
  ws_storage::data_dir().join("secrets.json")
}

impl Render for SecretsList {
  /// The search field and the add button, the form when open, then the secrets under a heading per category.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let query = self.filter.read(cx).value().trim().to_lowercase();
    let mut groups = self.secrets.categories();
    // Secrets without a category come last.
    groups.push(String::new());
    // A search shows the matches of every category, folded or not.
    let searching = !query.is_empty();
    let sections: Vec<_> = groups
      .into_iter()
      .filter_map(|category| {
        let rows: Vec<_> =
          self.secrets.items.iter().filter(|item| item.category == category && item.name.to_lowercase().contains(&query)).cloned().collect();
        (!rows.is_empty()).then_some((category, rows))
      })
      .collect();
    let total = self.secrets.items.len();
    v_flex()
      .gap_3()
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().child(soft_input(&self.filter, cx).prefix(Icon::empty().path("icons/search.svg").size_4())))
          .child(
            Button::new("secret-new")
              .label(if self.adding { "Close" } else { "Add secret" })
              .icon(Icon::empty().path(if self.adding { "icons/x.svg" } else { "icons/plus.svg" }))
              .small()
              .outline()
              .on_click(cx.listener(|this, _, _, cx| {
                this.adding = !this.adding;
                cx.notify();
              })),
          ),
      )
      .when(self.adding, |page| page.child(self.form(cx)))
      .children(sections.into_iter().map(|(category, rows)| {
        let folded = !searching && self.collapsed.contains(&category);
        v_flex()
          .gap_1()
          .child(self.group_header(&category, rows.len(), cx))
          .when(!folded, |group| {
            group.child(v_flex().p_1().rounded_md().border_1().border_color(palette.border).children(rows.iter().map(|item| self.row(item, cx))))
          })
      }))
      .when(total == 0, |list| list.child(Label::new("No secret is stored yet.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)))
      .when(total > 0 && searching && !self.secrets.items.iter().any(|item| item.name.to_lowercase().contains(&query)), |list| {
        list.child(Label::new("No secret matches the filter.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      })
      .child(
        Label::new("Contents stay in the macOS Keychain and are never shown again. A file reaches programs as the path of a private copy. Open terminals keep the values they started with; new terminals get the changes.")
          .text_size(FONT_SIZE_SM)
          .text_color(theme.muted_foreground),
      )
  }
}
