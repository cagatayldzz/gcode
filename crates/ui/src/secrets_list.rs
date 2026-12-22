//! The secrets list in Settings: values and files kept in the Keychain, grouped by category, and handed as environment
//! variables to the programs that were given access to them.

use crate::menu::MenuButton as _;
use crate::{
  components::{icon_tile, soft_input, CenteredModal as _},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    notification::Notification,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{collections::HashSet, path::PathBuf};
use ws_hosting::{
  secrets_transfer::{self, Content, Portable},
  secrets_vault, SecretKind, Secrets,
};
use ws_storage::ProcessKind;

/// A file chosen for import, read and waiting for the user to confirm.
struct ImportDraft {
  /// The file's name, shown in the review.
  source: SharedString,
  items: Vec<Portable>,
  /// How many of `items` already exist.
  conflicts: usize,
  /// Whether the secrets that already exist are replaced; otherwise they are kept.
  replace: bool,
}

/// An encrypted file chosen for import, waiting for its password.
struct LockedImport {
  source: SharedString,
  text: String,
}

/// How an export is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
  /// `NAME="value"` lines; files are left out.
  Env,
  /// A JSON bundle with files.
  Bundle,
  /// The bundle sealed under a password.
  Encrypted,
}

/// The list of secrets: a toolbar (filter, import, export, add), a form that adds one, an import review, and the secrets grouped
/// by category with a checkbox on each for bulk actions.
pub(crate) struct SecretsList {
  secrets: Secrets,
  /// Narrows the list to the names that contain the typed text.
  filter: Entity<InputState>,
  name: Entity<InputState>,
  value: Entity<InputState>,
  category: Entity<InputState>,
  /// What the secret in the form is for.
  description: Entity<InputState>,
  /// The description typed in a row that is being described.
  describe_input: Entity<InputState>,
  /// The secret whose description is being edited in its row.
  describing: Option<String>,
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
  /// The names ticked for a bulk action.
  selected: HashSet<String>,
  /// The new name typed in a row that is being renamed.
  rename_input: Entity<InputState>,
  /// The secret whose name is being edited in its row.
  renaming: Option<String>,
  /// A file read for import, until it is imported or dismissed.
  import: Option<ImportDraft>,
  /// An encrypted file that was chosen, until its password opens it or it is dismissed.
  locked: Option<LockedImport>,
  /// The secrets that wait for a password before they are exported encrypted.
  sealing: Option<Vec<String>>,
  /// The password of an encrypted export or import, and its repetition for an export.
  password: Entity<InputState>,
  password_again: Entity<InputState>,
  /// Whether a Keychain or file job runs in the background; buttons that start another one wait.
  working: bool,
  /// The running background job, kept on its owner so closing the page cancels it.
  job: Option<Task<()>>,
  /// The profile's settings: its trust and credential grants are edited from the rows' menus.
  model: Entity<SettingsModel>,
  _subscriptions: Vec<Subscription>,
}

impl SecretsList {
  /// Reads the list and prepares the form. `model` ties the list to a profile's window and holds the grants of its secrets.
  pub fn new(model: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter secrets"));
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME_OF_THE_VARIABLE"));
    let value = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Value"));
    let category = cx.new(|cx| InputState::new(window, cx).placeholder("Category (optional)"));
    let description = cx.new(|cx| InputState::new(window, cx).placeholder("What is it for? (optional)"));
    let describe_input = cx.new(|cx| InputState::new(window, cx).placeholder("What is it for?"));
    let move_input = cx.new(|cx| InputState::new(window, cx).placeholder("New category"));
    let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("NEW_NAME"));
    let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Password"));
    let password_again = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Repeat the password"));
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
    // Enter in a row's name field renames the secret.
    let on_rename = cx.subscribe_in(&rename_input, window, |this, input, event: &InputEvent, _, cx| {
      if let InputEvent::PressEnter { .. } = event {
        if let Some(old) = this.renaming.take() {
          let typed = input.read(cx).value().trim().to_owned();
          this.rename(&old, &typed, cx);
        }
      }
    });
    // Enter in a row's description field saves it.
    let on_describe = cx.subscribe_in(&describe_input, window, |this, input, event: &InputEvent, _, cx| {
      if let InputEvent::PressEnter { .. } = event {
        if let Some(name) = this.describing.take() {
          let typed = input.read(cx).value().to_string();
          this.describe(&name, &typed, cx);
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
      description,
      describe_input,
      describing: None,
      move_input,
      moving: None,
      adding,
      file: None,
      collapsed: HashSet::new(),
      error: None,
      selected: HashSet::new(),
      rename_input,
      renaming: None,
      import: None,
      locked: None,
      sealing: None,
      password,
      password_again,
      working: false,
      job: None,
      model,
      _subscriptions: vec![on_filter, on_value, on_move, on_rename, on_describe],
    }
  }

  /// Stores the typed value, or the chosen file, and clears the form. A failure is shown, not hidden.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_owned();
    let value = self.value.read(cx).value().to_string();
    let category = self.category.read(cx).value().trim().to_owned();
    let description = self.description.read(cx).value().to_string();
    let result = match &self.file {
      Some(path) => self.secrets.set_file(&name, &category, path),
      None => self.secrets.set(&name, &category, &value),
    };
    // A new value keeps the stored description, so only a typed one is written.
    let result = result.and_then(|()| if description.trim().is_empty() { Ok(()) } else { self.secrets.set_description(&name, &description) });
    match result {
      Ok(()) => {
        self.error = None;
        self.file = None;
        self.name.update(cx, |input, cx| input.set_value("", window, cx));
        self.value.update(cx, |input, cx| input.set_value("", window, cx));
        self.description.update(cx, |input, cx| input.set_value("", window, cx));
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
    self.job = Some(cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      this
        .update(cx, |this, cx| {
          this.file = Some(path);
          cx.notify();
        })
        .ok();
    }));
  }

  /// Asks for an `.env` file or a bundle and opens the import review for it. Nothing is stored before the user confirms.
  fn choose_import(&mut self, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    self.job = Some(cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      // Reading stays off the interface thread; a bundle with files can be large.
      let read = cx
        .background_spawn(async move {
          let text = std::fs::read_to_string(&path).map_err(|error| format!("Could not read the file: {error}"))?;
          let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
          if secrets_vault::is_sealed(&text) {
            return Ok((name, Err(text)));
          }
          secrets_transfer::parse(&text).map(|items| (name, Ok(items)))
        })
        .await;
      this
        .update(cx, |this, cx| {
          this.import = None;
          this.locked = None;
          this.sealing = None;
          match read {
            Ok((name, Ok(items))) => this.review(name.into(), items),
            // An encrypted file waits for its password before anything of it can be shown.
            Ok((name, Err(text))) => {
              this.error = None;
              this.locked = Some(LockedImport { source: name.into(), text });
            }
            Err(error) => this.error = Some(error.into()),
          }
          cx.notify();
        })
        .ok();
    }));
  }

  /// Opens the import review for what a file holds.
  fn review(&mut self, source: SharedString, items: Vec<Portable>) {
    let conflicts = self.secrets.conflicts(&items);
    self.error = None;
    self.import = Some(ImportDraft { source, items, conflicts, replace: false });
  }

  /// Opens the encrypted file with the typed password. The key derivation is slow on purpose, so it runs in the background.
  fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(locked) = self.locked.as_ref() else { return };
    let (source, text) = (locked.source.clone(), locked.text.clone());
    let password = self.password.read(cx).value().to_string();
    self.working = true;
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let opened = cx.background_spawn(async move { secrets_vault::open(&text, &password).and_then(|plain| secrets_transfer::parse(&plain)) }).await;
      this
        .update_in(cx, |this, window, cx| {
          this.working = false;
          match opened {
            Ok(items) => {
              this.locked = None;
              this.clear_passwords(window, cx);
              this.review(source, items);
            }
            Err(error) => this.error = Some(error.into()),
          }
          cx.notify();
        })
        .ok();
    }));
    cx.notify();
  }

  /// Empties the password fields so no password stays on the page.
  fn clear_passwords(&self, window: &mut Window, cx: &mut Context<Self>) {
    for input in [&self.password, &self.password_again] {
      input.update(cx, |input, cx| input.set_value("", window, cx));
    }
  }

  /// Checks the two passwords of an encrypted export, then asks where to write it.
  fn seal_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let password = self.password.read(cx).value().to_string();
    if password.chars().count() < secrets_vault::MIN_PASSWORD_CHARS {
      self.error = Some(format!("Use a password of at least {} characters.", secrets_vault::MIN_PASSWORD_CHARS).into());
    } else if password != self.password_again.read(cx).value().as_ref() {
      self.error = Some("The two passwords are not the same.".into());
    } else if let Some(names) = self.sealing.take() {
      self.error = None;
      self.clear_passwords(window, cx);
      self.export(names, ExportFormat::Encrypted, password, window, cx);
    }
    cx.notify();
  }

  /// Stores the reviewed import in the background, then shows what was added, replaced and left out.
  fn run_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(draft) = self.import.take() else { return };
    let (mut secrets, items, replace) = (self.secrets.clone(), draft.items, draft.replace);
    self.working = true;
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let (secrets, report) = cx
        .background_spawn(async move {
          let report = secrets.import(&items, replace);
          (secrets, report)
        })
        .await;
      this
        .update_in(cx, |this, window, cx| {
          this.secrets = secrets;
          this.working = false;
          this.error = (!report.skipped.is_empty()).then(|| format!("Left out: {}", report.skipped.join("; ")).into());
          let mut message = format!("Imported {} secret(s)", report.added + report.replaced);
          if report.replaced > 0 {
            message.push_str(&format!(", {} replaced", report.replaced));
          }
          window.push_notification(Notification::info(format!("{message}.")), cx);
          cx.notify();
        })
        .ok();
    }));
  }

  /// Warns that an export is readable text, then asks where to write it. An encrypted export asks for its password instead.
  fn confirm_export(&mut self, names: Vec<String>, format: ExportFormat, window: &mut Window, cx: &mut Context<Self>) {
    if names.is_empty() {
      return;
    }
    if format == ExportFormat::Encrypted {
      self.clear_passwords(window, cx);
      (self.import, self.locked, self.error, self.sealing) = (None, None, None, Some(names));
      cx.notify();
      return;
    }
    let list = cx.entity();
    let description = match format {
      ExportFormat::Env => "The file holds the values as plain text. Files are left out; use a bundle to include them.",
      ExportFormat::Bundle => "The file holds every value and file as plain text. Anyone who gets it can read them.",
      // Never reached: an encrypted export returned above.
      ExportFormat::Encrypted => "",
    };
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, names) = (list.clone(), names.clone());
      alert.centered_modal().title(format!("Export {} secret(s)?", names.len())).description(description).confirm().ok_text("Choose where…").on_ok(
        move |_, window, cx| {
          // Only the confirmed press asks for a destination.
          list.update(cx, |this, cx| this.export(names.clone(), format, String::new(), window, cx));
          true
        },
      )
    });
  }

  /// Asks for a destination, reads the contents from the Keychain in the background and writes the file for the user only.
  fn export(&mut self, names: Vec<String>, format: ExportFormat, password: String, window: &mut Window, cx: &mut Context<Self>) {
    let folder = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads")).unwrap_or_else(std::env::temp_dir);
    let suggested = match format {
      ExportFormat::Env => "secrets.env",
      ExportFormat::Bundle => "secrets.json",
      ExportFormat::Encrypted => "secrets.encrypted.json",
    };
    let selected = cx.prompt_for_new_path(&folder, Some(suggested));
    let secrets = self.secrets.clone();
    self.working = true;
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let destination = match selected.await {
        Ok(Ok(Some(destination))) => destination,
        _ => {
          this
            .update(cx, |this, cx| {
              this.working = false;
              cx.notify();
            })
            .ok();
          return;
        }
      };
      let written = cx
        .background_spawn(async move {
          let items = secrets.export(&names);
          if items.len() < names.len() {
            return Err(format!("{} secret(s) have no content in the Keychain.", names.len() - items.len()));
          }
          let (text, files) = match format {
            ExportFormat::Env => secrets_transfer::to_env(&items),
            ExportFormat::Bundle => (secrets_transfer::to_bundle(&items), 0),
            ExportFormat::Encrypted => (secrets_vault::seal(&secrets_transfer::to_bundle(&items), &password)?, 0),
          };
          // Atomic and readable by the user only, also when it replaces a file with looser permissions.
          ws_storage::write_private(&destination, text.as_bytes()).map_err(|error| format!("Could not write the file: {error}"))?;
          Ok((items.len() - files, files))
        })
        .await;
      this
        .update_in(cx, |this, window, cx| {
          this.working = false;
          match written {
            Ok((count, files)) => {
              this.error = None;
              let extra = if files > 0 { format!(" {files} file(s) were left out; export a bundle to include them.") } else { String::new() };
              window.push_notification(Notification::info(format!("Exported {count} secret(s).{extra}")), cx);
            }
            Err(error) => window.push_notification(crate::failure(error), cx),
          }
          cx.notify();
        })
        .ok();
    }));
  }

  /// Ticks or unticks one secret for the bulk actions.
  fn toggle(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
    if on {
      self.selected.insert(name.to_owned());
    } else {
      self.selected.remove(name);
    }
    cx.notify();
  }

  /// Gives a secret a new name and shows a failure; a selection of the old name moves with it.
  fn rename(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
    match self.secrets.rename(old, new) {
      Ok(()) => {
        self.error = None;
        // The grants follow the secret to its new name.
        self.change_trust(|trust| trust.rename_secret(old, new), cx);
        if self.selected.remove(old) {
          self.selected.insert(new.to_owned());
        }
      }
      Err(error) => self.error = Some(error.into()),
    }
    cx.notify();
  }

  /// Saves what a secret is for and shows a failure.
  fn describe(&mut self, name: &str, description: &str, cx: &mut Context<Self>) {
    self.error = self.secrets.set_description(name, description).err().map(Into::into);
    cx.notify();
  }

  /// Opens the description field in a row, holding the current text.
  fn start_describing(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    // One field of a row is edited at a time.
    (self.moving, self.renaming) = (None, None);
    let current = self.secrets.items.iter().find(|item| item.name == name).map(|item| item.description.clone()).unwrap_or_default();
    self.describe_input.update(cx, |input, cx| {
      input.set_value(current, window, cx);
      input.focus(window, cx);
    });
    self.describing = Some(name);
    cx.notify();
  }

  /// Opens the rename field in a row.
  fn start_rename(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    (self.moving, self.describing) = (None, None);
    self.rename_input.update(cx, |input, cx| {
      input.set_value(name.clone(), window, cx);
      input.focus(window, cx);
    });
    self.renaming = Some(name);
    cx.notify();
  }

  /// Opens the form with the name and category of a stored secret, so saving replaces its value or file.
  fn start_replace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
    let category = self.secrets.items.iter().find(|item| item.name == name).map(|item| item.category.clone()).unwrap_or_default();
    self.name.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
    self.category.update(cx, |input, cx| input.set_value(category, window, cx));
    let description = self.secrets.items.iter().find(|item| item.name == name).map(|item| item.description.clone()).unwrap_or_default();
    self.description.update(cx, |input, cx| input.set_value(description, window, cx));
    self.value.update(cx, |input, cx| {
      input.set_value("", window, cx);
      input.focus(window, cx);
    });
    self.file = None;
    self.error = None;
    self.adding = true;
    cx.notify();
  }

  /// Moves every secret in `names` to `category` (empty for none).
  fn move_many(&mut self, names: &[String], category: &str, cx: &mut Context<Self>) {
    for name in names {
      if let Err(error) = self.secrets.set_category(name, category) {
        self.error = Some(error.into());
        break;
      }
    }
    self.collapsed.remove(category);
    cx.notify();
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

  /// Asks in a modal before deleting secrets, so a stray click never removes one.
  fn confirm_delete(&mut self, names: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    let title = if names.len() == 1 {
      SharedString::from(format!("Delete {}?", names[0]))
    } else {
      SharedString::from(format!("Delete {} secrets?", names.len()))
    };
    let list = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, names) = (list.clone(), names.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description("The values are removed from the Keychain. Open terminals keep the values they started with.")
        .confirm()
        .ok_text("Delete")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          // Only the confirmed press removes the secrets; the Keychain work runs in the background.
          list.update(cx, |this, cx| this.remove_many(names.clone(), window, cx));
          true
        })
    });
  }

  /// Deletes secrets in the background and drops them from the selection.
  fn remove_many(&mut self, names: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    let mut secrets = self.secrets.clone();
    for name in &names {
      self.selected.remove(name);
    }
    self.working = true;
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let (secrets, removed, failure) = cx
        .background_spawn(async move {
          let (mut removed, mut failure) = (Vec::new(), None);
          for name in &names {
            // A secret that cannot be removed stays listed with its content; the first reason is shown.
            match secrets.remove(name) {
              Ok(()) => removed.push(name.clone()),
              Err(error) => failure = failure.or(Some(error)),
            }
          }
          (secrets, removed, failure)
        })
        .await;
      this
        .update(cx, |this, cx| {
          this.secrets = secrets;
          this.working = false;
          this.error = failure.map(SharedString::from);
          // A deleted secret keeps no access, so a new secret with the same name starts without any.
          for name in &removed {
            this.change_trust(|trust| trust.forget_secret(name), cx);
          }
          cx.notify();
        })
        .ok();
    }));
  }

  /// Applies a change to the profile's trust and grants and says so when it cannot be saved.
  fn change_trust(&mut self, change: impl FnOnce(&mut ws_storage::Trust), cx: &mut Context<Self>) {
    let result = self.model.update(cx, |model, cx| model.change_trust(change, cx));
    if let Err(error) = result {
      self.error = Some(format!("Could not save the credential access: {error}").into());
    }
  }

  /// Turns one grant of a secret on or off.
  fn toggle_grant(&mut self, grant: ws_storage::Grant, cx: &mut Context<Self>) {
    self.change_trust(
      |trust| {
        if trust.has(&grant) {
          trust.revoke(&grant);
        } else {
          trust.grant(grant);
        }
      },
      cx,
    );
    cx.notify();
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
                .native_dropdown_menu(move |menu, _, _| {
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
      .child(soft_input(&self.description, cx))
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

  /// One row: a checkbox, the icon, the name (or its rename field) and what it holds, who receives it and a menu of actions.
  fn row(&self, item: &ws_hosting::Secret, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (icon, detail) = match &item.kind {
      SecretKind::Text => ("icons/key-round.svg", "Value".to_string()),
      SecretKind::File { file_name } => ("icons/file.svg", format!("File: {file_name}")),
    };
    let (moved, started, ticked) = (item.name.clone(), item.name.clone(), item.name.clone());
    let (categories, current, list) = (self.secrets.categories(), item.category.clone(), cx.entity());
    let moving = self.moving.as_deref() == Some(item.name.as_str());
    let renaming = self.renaming.as_deref() == Some(item.name.as_str());
    let describing = self.describing.as_deref() == Some(item.name.as_str());
    let description = item.description.clone();
    let palette = colors(cx);
    let receivers = self.receivers(&item.name, cx);
    let selected = self.selected.contains(&item.name);
    let menu_list = list.clone();
    let name = item.name.clone();
    let model = self.model.clone();
    h_flex()
      .id(SharedString::from(format!("secret-{}", item.name)))
      .gap_3()
      .items_center()
      .px_3()
      .py_2()
      .hover(|row| row.bg(palette.hover))
      .child(
        Checkbox::new(SharedString::from(format!("secret-pick-{}", item.name)))
          .checked(selected)
          .on_click(cx.listener(move |this, checked: &bool, _, cx| this.toggle(&ticked, *checked, cx))),
      )
      .child(icon_tile(icon, None, &palette))
      .child(if renaming {
        // The row's own field for the new name, with a button that gives up.
        h_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          .items_center()
          .child(div().flex_1().child(soft_input(&self.rename_input, cx)))
          .child(
            Button::new(SharedString::from(format!("secret-rename-cancel-{}", item.name)))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/x.svg"))
              .tooltip("Cancel")
              .on_click(cx.listener(|this, _, _, cx| {
                this.renaming = None;
                cx.notify();
              })),
          )
          .into_any_element()
      } else {
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(item.name.clone()).font_weight(FontWeight::MEDIUM))
          .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
          .when(!describing && !description.is_empty(), |column| column.child(Label::new(description.clone()).text_size(FONT_SIZE_SM)))
          .when(describing, |column| {
            // The row's own field for the description, with a button that gives up.
            column.child(
              h_flex().gap_1().items_center().child(div().flex_1().child(soft_input(&self.describe_input, cx))).child(
                Button::new(SharedString::from(format!("secret-describe-cancel-{}", item.name)))
                  .ghost()
                  .xsmall()
                  .icon(Icon::empty().path("icons/x.svg"))
                  .tooltip("Cancel")
                  .on_click(cx.listener(|this, _, _, cx| {
                    this.describing = None;
                    cx.notify();
                  })),
              ),
            )
          })
          .into_any_element()
      })
      // Who receives it, without opening its menu.
      .children(receivers.into_iter().map(|receiver| {
        div().flex_none().px_1p5().rounded_md().bg(palette.surface_alt).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(receiver)
      }))
      // The field for a category that does not exist yet, while one is being typed.
      .when(moving, |row| row.child(div().w_40().flex_none().child(soft_input(&self.move_input, cx))))
      .child(
        Button::new(SharedString::from(format!("secret-actions-{}", item.name)))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/ellipsis.svg"))
          .tooltip("Actions")
          .native_dropdown_menu(move |menu, _, cx| {
            let (rename, replace, delete) = (menu_list.clone(), menu_list.clone(), menu_list.clone());
            let (n1, n2, n3, n4, n5) = (name.clone(), name.clone(), name.clone(), name.clone(), name.clone());
            let (describe, n6) = (menu_list.clone(), name.clone());
            let mut menu = menu
              .item(
                PopupMenuItem::new("Rename").on_click(move |_, window, cx| rename.update(cx, |this, cx| this.start_rename(n1.clone(), window, cx))),
              )
              .item(
                PopupMenuItem::new("Edit description")
                  .on_click(move |_, window, cx| describe.update(cx, |this, cx| this.start_describing(n6.clone(), window, cx))),
              )
              .item(
                PopupMenuItem::new("Replace value…")
                  .on_click(move |_, window, cx| replace.update(cx, |this, cx| this.start_replace(&n2, window, cx))),
              )
              .item(PopupMenuItem::new("Copy name").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(n3.clone()));
              }))
              .separator()
              .label("Move to");
            for category in categories.iter().filter(|category| **category != current) {
              let (list, name, target) = (menu_list.clone(), moved.clone(), category.clone());
              menu = menu
                .item(PopupMenuItem::new(category.clone()).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, &target, cx))));
            }
            let (list_new, name_new) = (menu_list.clone(), started.clone());
            menu = menu.item(
              PopupMenuItem::new("New category…")
                .on_click(move |_, window, cx| list_new.update(cx, |this, cx| this.start_moving(name_new.clone(), window, cx))),
            );
            if !current.is_empty() {
              let (list, name) = (menu_list.clone(), moved.clone());
              menu = menu.item(PopupMenuItem::new("No category").on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, "", cx))));
            }
            let menu = menu
              .separator()
              .label("Who may receive it")
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Shell), "Shells in every trusted project", cx))
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Script), "Scripts in every trusted project", cx))
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Agent), "Agents in every trusted project", cx));
            // A project grant is listed for each trusted project: an untrusted one gets nothing even if it is ticked.
            let menu = model.read(cx).trust.projects.clone().into_iter().fold(menu, |menu, project| {
              let folder = project.file_name().map_or_else(|| project.display().to_string(), |name| name.to_string_lossy().into_owned());
              menu.item(access_item(&menu_list, &model, &n5, Some(project), None, &format!("Everything in {folder}"), cx))
            });
            menu.separator().item(
              PopupMenuItem::new("Delete")
                .on_click(move |_, window, cx| delete.update(cx, |this, cx| this.confirm_delete(vec![n4.clone()], window, cx))),
            )
          }),
      )
  }

  /// Short words for who may receive a secret: the kinds of process in every trusted project, and how many projects get it for
  /// everything. Empty when nobody does.
  fn receivers(&self, name: &str, cx: &App) -> Vec<String> {
    let trust = &self.model.read(cx).trust;
    let grants = trust.grants.iter().filter(|grant| grant.secret == name);
    let kinds = grants.clone().filter(|grant| grant.project.is_none()).filter_map(|grant| grant.process).map(|process| match process {
      ProcessKind::Shell => "Shells",
      ProcessKind::Script => "Scripts",
      ProcessKind::Agent => "Agents",
    });
    let mut words: Vec<String> = kinds.map(str::to_owned).collect();
    match grants.filter(|grant| grant.project.is_some()).count() {
      0 => {}
      1 => words.push("1 project".to_owned()),
      count => words.push(format!("{count} projects")),
    }
    words
  }

  /// The title row of a category: a checkbox that ticks the whole group, a fold toggle, the name and how many secrets it holds.
  fn group_header(&self, category: &str, names: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let folded = self.collapsed.contains(category);
    let title = if category.is_empty() { "No category".to_string() } else { category.to_owned() };
    let key = category.to_owned();
    let count = names.len();
    let all = names.iter().all(|name| self.selected.contains(name));
    h_flex()
      .gap_3()
      .items_center()
      .px_3()
      .py_2p5()
      .child(Checkbox::new(SharedString::from(format!("secret-group-pick-{category}"))).checked(all).on_click(cx.listener(
        move |this, checked: &bool, _, cx| {
          for name in &names {
            this.toggle(name, *checked, cx);
          }
        },
      )))
      .child(
        h_flex()
          .id(SharedString::from(format!("secret-group-{category}")))
          .gap_1()
          .items_center()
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
          .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
          .child(
            div()
              .px_1p5()
              .rounded_md()
              .bg(colors(cx).surface_alt)
              .text_size(FONT_SIZE_SM)
              .text_color(theme.muted_foreground)
              .child(count.to_string()),
          ),
      )
  }

  /// The two ways to export, as a dropdown menu of `names`.
  fn export_menu(&self, id: &'static str, label: &'static str, names: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement {
    let list = cx.entity();
    Button::new(id)
      .label(label)
      .icon(Icon::empty().path("icons/upload.svg"))
      .small()
      .outline()
      .disabled(self.working || names.is_empty())
      .native_dropdown_menu(move |menu, _, _| {
        let (env, bundle, sealed) = (list.clone(), list.clone(), list.clone());
        let (env_names, bundle_names, sealed_names) = (names.clone(), names.clone(), names.clone());
        menu
          .item(PopupMenuItem::new("As encrypted bundle (values and files)").on_click(move |_, window, cx| {
            sealed.update(cx, |this, cx| this.confirm_export(sealed_names.clone(), ExportFormat::Encrypted, window, cx))
          }))
          .item(
            PopupMenuItem::new("As .env file (values only)")
              .on_click(move |_, window, cx| env.update(cx, |this, cx| this.confirm_export(env_names.clone(), ExportFormat::Env, window, cx))),
          )
          .item(
            PopupMenuItem::new("As plain bundle (values and files)").on_click(move |_, window, cx| {
              bundle.update(cx, |this, cx| this.confirm_export(bundle_names.clone(), ExportFormat::Bundle, window, cx))
            }),
          )
      })
  }

  /// The review of a file chosen for import: what it holds, whether to replace the secrets that exist, and the confirm button.
  fn import_review(&self, draft: &ImportDraft, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let files = draft.items.iter().filter(|item| matches!(item.content, Content::File { .. })).count();
    let fresh = draft.items.len() - draft.conflicts;
    let mut summary = format!("{} secret(s): {fresh} new", draft.items.len());
    if draft.conflicts > 0 {
      summary.push_str(&format!(", {} already stored", draft.conflicts));
    }
    if files > 0 {
      summary.push_str(&format!(", {files} file(s)"));
    }
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Label::new(format!("Import {}", draft.source)).font_weight(FontWeight::SEMIBOLD))
      .child(Label::new(summary).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      .when(draft.conflicts > 0, |panel| {
        panel.child(
          Checkbox::new("secret-import-replace")
            .label(format!("Replace the {} that already exist (otherwise they are kept)", draft.conflicts))
            .checked(draft.replace)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
              if let Some(draft) = this.import.as_mut() {
                draft.replace = *checked;
              }
              cx.notify();
            })),
        )
      })
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("secret-import-run")
              .label("Import")
              .icon(Icon::empty().path("icons/download.svg"))
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(|this, _, window, cx| this.run_import(window, cx))),
          )
          .child(Button::new("secret-import-cancel").label("Cancel").small().ghost().on_click(cx.listener(|this, _, _, cx| {
            this.import = None;
            cx.notify();
          }))),
      )
  }

  /// The password panel of an encrypted export (two fields) or of an encrypted file being imported (one field).
  fn password_panel(&self, title: SharedString, confirm: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
      .child(soft_input(&self.password, cx).mask_toggle())
      .when(confirm, |panel| {
        panel.child(soft_input(&self.password_again, cx).mask_toggle()).child(
          Label::new("The password cannot be recovered. Without it the file cannot be opened.")
            .text_size(FONT_SIZE_SM)
            .text_color(cx.theme().muted_foreground),
        )
      })
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("secret-password-run")
              .label(if confirm { "Choose where…" } else { "Unlock" })
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(move |this, _, window, cx| if confirm { this.seal_export(window, cx) } else { this.unlock(window, cx) })),
          )
          .child(Button::new("secret-password-cancel").label("Cancel").small().ghost().on_click(cx.listener(|this, _, window, cx| {
            (this.sealing, this.locked, this.error) = (None, None, None);
            this.clear_passwords(window, cx);
            cx.notify();
          }))),
      )
  }

  /// The bar shown while secrets are ticked: how many, and the actions that apply to all of them.
  fn selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let mut names: Vec<String> = self.selected.iter().cloned().collect();
    names.sort();
    let (categories, list) = (self.secrets.categories(), cx.entity());
    let (move_names, delete_names) = (names.clone(), names.clone());
    let delete_list = list.clone();
    h_flex()
      .gap_2()
      .items_center()
      .px_3()
      .py_2()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(div().flex_1().child(Label::new(format!("{} selected", names.len())).text_color(theme.muted_foreground)))
      .child(
        Button::new("secret-bulk-move").label("Move to").icon(Icon::empty().path("icons/folder-input.svg")).small().outline().native_dropdown_menu(
          move |menu, _, _| {
            let mut menu = menu;
            for category in &categories {
              let (list, names, target) = (list.clone(), move_names.clone(), category.clone());
              menu = menu
                .item(PopupMenuItem::new(category.clone()).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_many(&names, &target, cx))));
            }
            let (list, names) = (list.clone(), move_names.clone());
            menu.item(PopupMenuItem::new("No category").on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_many(&names, "", cx))))
          },
        ),
      )
      .child(self.export_menu("secret-bulk-export", "Export", names, cx))
      .child(
        Button::new("secret-bulk-delete")
          .label("Delete")
          .icon(Icon::empty().path("icons/trash.svg"))
          .small()
          .outline()
          .disabled(self.working)
          .on_click(move |_, window, cx| {
            let names = delete_names.clone();
            delete_list.update(cx, |this, cx| this.confirm_delete(names, window, cx));
          }),
      )
      .child(Button::new("secret-bulk-clear").label("Clear").small().ghost().on_click(cx.listener(|this, _, _, cx| {
        this.selected.clear();
        cx.notify();
      })))
  }
}

/// Whether the name or the description of `item` holds `query`, which is in lower case.
fn matches_filter(item: &ws_hosting::Secret, query: &str) -> bool {
  item.name.to_lowercase().contains(query) || item.description.to_lowercase().contains(query)
}

/// Where the list is kept: the data directory, shared by every profile.
pub(crate) fn secrets_path() -> PathBuf {
  ws_storage::data_dir().join("secrets.json")
}

impl Render for SecretsList {
  /// The toolbar, the form and the import review when open, the selection bar, then the secrets under a heading per category.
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
        let rows: Vec<_> = self.secrets.items.iter().filter(|item| item.category == category && matches_filter(item, &query)).cloned().collect();
        (!rows.is_empty()).then_some((category, rows))
      })
      .collect();
    let total = self.secrets.items.len();
    let all_names: Vec<String> = self.secrets.items.iter().map(|item| item.name.clone()).collect();
    v_flex()
      .gap_3()
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().child(soft_input(&self.filter, cx).prefix(Icon::empty().path("icons/search.svg").size_4())))
          .child(
            Button::new("secret-import")
              .label("Import")
              .icon(Icon::empty().path("icons/download.svg"))
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(|this, _, _, cx| this.choose_import(cx))),
          )
          .child(self.export_menu("secret-export", "Export all", all_names, cx))
          .child(
            Button::new("secret-new")
              .label(if self.adding { "Close" } else { "Add secret" })
              .icon(Icon::empty().path(if self.adding { "icons/x.svg" } else { "icons/plus.svg" }))
              .small()
              .primary()
              .on_click(cx.listener(|this, _, _, cx| {
                this.adding = !this.adding;
                cx.notify();
              })),
          ),
      )
      .when(self.adding, |page| page.child(self.form(cx)))
      .when_some(self.import.as_ref(), |page, draft| page.child(self.import_review(draft, cx)))
      .when_some(self.locked.as_ref().map(|locked| locked.source.clone()), |page, source| {
        page.child(self.password_panel(format!("Open {source}").into(), false, cx))
      })
      .when_some(self.sealing.as_ref().map(Vec::len), |page, count| {
        page.child(self.password_panel(format!("Encrypt {count} secret(s)").into(), true, cx))
      })
      .when(!self.selected.is_empty(), |page| page.child(self.selection_bar(cx)))
      .when(!self.adding && self.import.is_none(), |page| {
        page.children(self.error.clone().map(|error| Label::new(error).text_size(FONT_SIZE_SM).text_color(theme.danger)))
      })
      .children(sections.into_iter().map(|(category, rows)| {
        let folded = !searching && self.collapsed.contains(&category);
        let names = rows.iter().map(|item| item.name.clone()).collect();
        v_flex()
          .rounded_md()
          .border_1()
          .border_color(palette.border)
          .bg(palette.surface)
          .overflow_hidden()
          .child(self.group_header(&category, names, cx))
          .when(!folded, |group| {
            group.children(rows.iter().map(|item| div().border_t_1().border_color(palette.border).child(self.row(item, cx))))
          })
      }))
      .when(total == 0, |list| list.child(Label::new("No secret is stored yet. Add one, or import an .env file.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)))
      .when(total > 0 && searching && !self.secrets.items.iter().any(|item| matches_filter(item, &query)), |list| {
        list.child(Label::new("No secret matches the filter.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      })
      // Export all keeps the secrets alone; a full backup also holds the settings and projects and can run on a schedule.
      .child(
        h_flex().gap_1().items_center().child(Label::new("Settings, projects and secrets together, on a schedule:").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)).child(
          Button::new("secret-full-backup").label("Full backup").small().ghost().on_click(|_, window, cx| {
            window.dispatch_action(Box::new(crate::ShowBackupSettings), cx);
          }),
        ),
      )
      .child(
        Label::new("Contents stay in the macOS Keychain and are never shown again. A file reaches programs as the path of a private copy. Open terminals keep the values they started with; new terminals get the changes.")
          .text_size(FONT_SIZE_SM)
          .text_color(theme.muted_foreground),
      )
  }
}

/// One menu entry that shows, and flips, whether `secret` may go to `process` (any kind for `None`) in `project` (every trusted
/// project for `None`). A checked entry is a recorded grant; it takes effect only in trusted projects.
fn access_item(
  list: &Entity<SecretsList>,
  model: &Entity<SettingsModel>,
  secret: &str,
  project: Option<PathBuf>,
  process: Option<ProcessKind>,
  label: &str,
  cx: &App,
) -> PopupMenuItem {
  let grant = ws_storage::Grant { secret: secret.to_owned(), project, process };
  let ticked = model.read(cx).trust.has(&grant);
  let list = list.clone();
  PopupMenuItem::new(label.to_owned()).checked(ticked).on_click(move |_, _, cx| list.update(cx, |this, cx| this.toggle_grant(grant.clone(), cx)))
}
