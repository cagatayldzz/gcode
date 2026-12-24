//! The secrets list in Settings: values and files kept in the Keychain, grouped by category, and handed as environment
//! variables to the programs that were given access to them.

use crate::strings::{tr, trf};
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
    menu::PopupMenuItem,
    notification::Notification,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{collections::HashSet, path::PathBuf};
use ws_hosting::{
  secrets_transfer::{self, Portable},
  secrets_vault, Secrets,
};
use ws_storage::ProcessKind;

mod rows;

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
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Filter secrets")));
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("NAME_OF_THE_VARIABLE")));
    let value = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(tr("Value")));
    let category = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Category (optional)")));
    let description = cx.new(|cx| InputState::new(window, cx).placeholder(tr("What is it for? (optional)")));
    let describe_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("What is it for?")));
    let move_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("New category")));
    let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("NEW_NAME")));
    let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(tr("Password")));
    let password_again = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(tr("Repeat the password")));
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
          let text = std::fs::read_to_string(&path).map_err(|error| trf("Could not read the file: {error}", &[&error]))?;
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
      self.error = Some(trf("Use a password of at least {} characters.", &[&secrets_vault::MIN_PASSWORD_CHARS]).into());
    } else if password != self.password_again.read(cx).value().as_ref() {
      self.error = Some(tr("The two passwords are not the same.").into());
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
          this.error = (!report.skipped.is_empty()).then(|| trf("Left out: {}", &[&(report.skipped.join("; "))]).into());
          let mut message = trf("Imported {} secret(s)", &[&(report.added + report.replaced)]);
          if report.replaced > 0 {
            message.push_str(&trf(", {} replaced", &[&report.replaced]));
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
      ExportFormat::Env => tr("The file holds the values as plain text. Files are left out; use a bundle to include them."),
      ExportFormat::Bundle => tr("The file holds every value and file as plain text. Anyone who gets it can read them."),
      // Never reached: an encrypted export returned above.
      ExportFormat::Encrypted => "",
    };
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, names) = (list.clone(), names.clone());
      alert
        .centered_modal()
        .title(trf("Export {} secret(s)?", &[&names.len()]))
        .description(description)
        .confirm()
        .ok_text(tr("Choose where…"))
        .on_ok(move |_, window, cx| {
          // Only the confirmed press asks for a destination.
          list.update(cx, |this, cx| this.export(names.clone(), format, String::new(), window, cx));
          true
        })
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
            return Err(trf("{} secret(s) have no content in the Keychain.", &[&(names.len() - items.len())]));
          }
          let (text, files) = match format {
            ExportFormat::Env => secrets_transfer::to_env(&items),
            ExportFormat::Bundle => (secrets_transfer::to_bundle(&items), 0),
            ExportFormat::Encrypted => (secrets_vault::seal(&secrets_transfer::to_bundle(&items), &password)?, 0),
          };
          // Atomic and readable by the user only, also when it replaces a file with looser permissions.
          ws_storage::write_private(&destination, text.as_bytes()).map_err(|error| trf("Could not write the file: {error}", &[&error]))?;
          Ok((items.len() - files, files))
        })
        .await;
      this
        .update_in(cx, |this, window, cx| {
          this.working = false;
          match written {
            Ok((count, files)) => {
              this.error = None;
              let extra = if files > 0 { trf(" {files} file(s) were left out; export a bundle to include them.", &[&files]) } else { String::new() };
              window.push_notification(Notification::info(trf("Exported {count} secret(s).{extra}", &[&count, &extra])), cx);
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
      SharedString::from(trf("Delete {}?", &[&(names[0])]))
    } else {
      SharedString::from(trf("Delete {} secrets?", &[&names.len()]))
    };
    let list = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, names) = (list.clone(), names.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(tr("The values are removed from the Keychain. Open terminals keep the values they started with."))
        .confirm()
        .ok_text(tr("Delete"))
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
      self.error = Some(trf("Could not save the credential access: {error}", &[&error]).into());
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
              .label(tr("Import"))
              .icon(Icon::empty().path("icons/download.svg"))
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(|this, _, _, cx| this.choose_import(cx))),
          )
          .child(self.export_menu("secret-export", tr("Export all"), all_names, cx))
          .child(
            Button::new("secret-new")
              .label(if self.adding { tr("Close") } else { tr("Add secret") })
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
        page.child(self.password_panel(trf("Open {source}", &[&source]).into(), false, cx))
      })
      .when_some(self.sealing.as_ref().map(Vec::len), |page, count| {
        page.child(self.password_panel(trf("Encrypt {count} secret(s)", &[&count]).into(), true, cx))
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
      .when(total == 0, |list| list.child(Label::new(tr("No secret is stored yet. Add one, or import an .env file.")).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)))
      .when(total > 0 && searching && !self.secrets.items.iter().any(|item| matches_filter(item, &query)), |list| {
        list.child(Label::new(tr("No secret matches the filter.")).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      })
      // Export all keeps the secrets alone; a full backup also holds the settings and projects and can run on a schedule.
      .child(
        h_flex().gap_1().items_center().child(Label::new(tr("Settings, projects and secrets together, on a schedule:")).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)).child(
          Button::new("secret-full-backup").label(tr("Full backup")).small().ghost().on_click(|_, window, cx| {
            window.dispatch_action(Box::new(crate::ShowBackupSettings), cx);
          }),
        ),
      )
      .child(
        Label::new(tr("Contents stay in the macOS Keychain and are never shown again. A file reaches programs as the path of a private copy. Open terminals keep the values they started with; new terminals get the changes."))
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
