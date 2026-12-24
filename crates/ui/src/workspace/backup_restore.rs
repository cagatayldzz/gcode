//! Restoring from a backup: the person picks an archive, sees what it would change (the report of a dry run, the same one the command line
//! tool prints), chooses the sections and whether to merge, and confirms. Nothing is written before that. A checklist then says what is left
//! to do: accounts to sign in, trust to review, missing projects and the restart.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::input::InputState;
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use ws_hosting::{
  backup::{self, Environment, OnConflict, RestoreArgs, Restored},
  r2::{self, R2Config, SECRET_KEY},
  secrets_backup::{points_store, schedule_store, secrets_store},
};
use ws_storage::{Archive, SECRETS_SECTION};

/// The most rows a list in these dialogs shows before it says how many more there are.
const LISTED: usize = 8;

/// What the person has chosen in the review of a backup.
#[derive(Default)]
struct Choice {
  /// Keep what is here and add what the backup has, instead of replacing it.
  merge: bool,
  /// The sections that were unticked.
  skipped: HashSet<String>,
}

/// The home folder and the clock the engine needs, with the real credential stores.
fn run_engine<T>(work: impl FnOnce(&Environment) -> Result<T, String>) -> Result<T, String> {
  let (store, points) = (secrets_store(), points_store());
  let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
  work(&Environment { data_dir: ws_storage::data_dir(), home, store: &store, points: &points, now })
}

/// A short line for a section of the review: what it holds and what it replaces.
fn describe_section(preview: &ws_storage::SectionPreview) -> String {
  let held = if preview.items > 0 { trf("{} item(s)", &[&preview.items]) } else { trf("{} document(s)", &[&preview.documents]) };
  match preview.replaces.len() {
    0 => held,
    count => trf("{held}, replaces {count} file(s) here", &[&held, &count]),
  }
}

impl Workspace {
  /// Asks for a backup file, reads it in the background and opens the review. Works with an empty data folder and in safe start: it needs
  /// no project and no account.
  pub(super) fn restore_from_backup(&mut self, _: &crate::RestoreFromBackup, window: &mut Window, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr("Restore").into()) });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(file) = paths.into_iter().next() else { return };
      let _ = this.update_in(cx, |this, window, cx| this.open_backup(file, window, cx));
    })
    .detach();
  }

  /// Fetches the copy kept in R2 into the data folder and opens the review of it.
  pub(super) fn restore_from_r2(&mut self, _: &crate::RestoreFromR2, window: &mut Window, cx: &mut Context<Self>) {
    let data_dir = ws_storage::data_dir();
    let Some(config) = R2Config::load(&data_dir) else {
      window.push_notification(Notification::info(tr("Set up Cloudflare R2 first.")), cx);
      self.open_settings_page("Backup", window, cx);
      return;
    };
    window.push_notification(Notification::info(tr("Downloading from R2…")), cx);
    let fetched = cx.background_spawn(async move {
      let secret = schedule_store().get(SECRET_KEY).ok_or(tr("The secret access key is not in the credential store. Save it again."))?;
      let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
      let bytes = r2::download(&config, &secret, &config.endpoint(), now)?;
      let file = data_dir.join("r2-download");
      ws_storage::write_private(&file, &bytes).map_err(|error| trf("Could not keep the download: {error}", &[&error]))?;
      Ok::<_, String>(file)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = fetched.await;
      let _ = this.update_in(cx, |this, window, cx| match result {
        Ok(file) => this.open_backup(file, window, cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Reads a backup file in the background and opens the review of it.
  fn open_backup(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    cx.spawn_in(window, async move |this, cx| {
      let path = file.clone();
      // The dry run is the report of the real run; it writes nothing.
      let reviewed = cx
        .background_spawn(async move {
          let has_secrets = Archive::read(&path)?.section(SECRETS_SECTION).is_some();
          let preview = run_engine(|env| backup::restore(env, &path, &RestoreArgs { dry_run: true, ..RestoreArgs::default() }, None))?;
          Ok::<_, String>((preview, has_secrets))
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| match reviewed {
        Ok((preview, has_secrets)) => this.review_restore(file, preview, has_secrets, window, cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Shows what the backup would change, with a tick for each section, the choice to merge, the password of the secrets and the
  /// buttons. The choice lives outside the dialog, which is drawn again after each click.
  fn review_restore(&mut self, file: PathBuf, preview: Restored, has_secrets: bool, window: &mut Window, cx: &mut Context<Self>) {
    let choice: Rc<RefCell<Choice>> = Rc::default();
    let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(tr("Password or recovery key for the secrets")));
    let workspace = cx.entity();
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, cx| {
      let report = &preview.report;
      let sections: Vec<AnyElement> = report
        .previews
        .iter()
        .map(|section| {
          let name = section.name.clone();
          let on = !choice.borrow().skipped.contains(&name);
          let toggled = (choice.clone(), name.clone());
          let review_only = section.name.starts_with("trust/");
          v_flex()
            .gap_0p5()
            .child(Checkbox::new(SharedString::from(format!("restore-section-{name}"))).label(name.clone()).checked(on).on_click(
              move |checked: &bool, window, _| {
                let (choice, name) = &toggled;
                if *checked {
                  choice.borrow_mut().skipped.remove(name);
                } else {
                  choice.borrow_mut().skipped.insert(name.clone());
                }
                window.refresh();
              },
            ))
            .child(
              div().pl_6().child(
                Label::new(if review_only { tr("listed for review, not applied").to_owned() } else { describe_section(section) })
                  .text_size(FONT_SIZE_SM)
                  .text_color(muted),
              ),
            )
            .into_any_element()
        })
        .collect();
      let notice = |text: String| Label::new(text).text_size(FONT_SIZE_SM).text_color(muted);
      let merge = choice.clone();
      let merge_on = choice.borrow().merge;
      let (send, close) = (workspace.clone(), choice.clone());
      let (file, field, secrets_on) = (file.clone(), password.clone(), has_secrets);
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("Restore from a backup")).p_5().child(
        v_flex()
          .gap_3()
          .child(notice(
            tr("Nothing is written until you press Restore. The files that change are copied first, so Undo restore can put them back.").to_owned(),
          ))
          .child(v_flex().id("restore-sections").max_h_64().overflow_y_scrollbar().gap_2().children(sections))
          .child(Checkbox::new("restore-merge").label(tr("Keep what is here and add what the backup has")).checked(merge_on).on_click(
            move |checked: &bool, window, _| {
              merge.borrow_mut().merge = *checked;
              window.refresh();
            },
          ))
          .when(!report.missing_projects.is_empty(), |list| {
            list.child(notice(trf("{} project folder(s) are not on this machine; they stay in the list.", &[&report.missing_projects.len()])))
          })
          .when(!report.sign_in.is_empty(), |list| {
            list.child(notice(trf("{} account(s) need to sign in again; tokens are never backed up.", &[&report.sign_in.len()])))
          })
          .when(report.trust.is_some(), |list| {
            list.child(notice(tr("Trusted projects and credential grants are not applied; you decide again on this machine.").to_owned()))
          })
          .when(secrets_on, |list| {
            list
              .child(crate::components::soft_input(&field, cx))
              .child(notice(tr("Leave the password empty to restore everything but the secrets.").to_owned()))
          })
          .child(
            h_flex()
              .gap_2()
              .justify_end()
              .child(Button::new("restore-cancel").label(tr("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
              .child(Button::new("restore-run").primary().label(tr("Restore")).on_click({
                let report_sections: Vec<String> = report.previews.iter().map(|section| section.name.clone()).collect();
                move |_, window, cx| {
                  let chosen = close.borrow();
                  let mut sections: Vec<String> = report_sections.iter().filter(|name| !chosen.skipped.contains(*name)).cloned().collect();
                  let merge = chosen.merge;
                  drop(chosen);
                  let typed = field.read(cx).value().to_string();
                  // The secrets are included when a password was typed for them.
                  if secrets_on && !typed.is_empty() {
                    sections.push(SECRETS_SECTION.to_owned());
                  }
                  window.close_dialog(cx);
                  let (file, typed) = (file.clone(), typed);
                  send.update(cx, |this, cx| this.run_restore(file, sections, merge, typed, window, cx));
                }
              })),
          ),
      )
    });
  }

  /// Restores the chosen sections in the background and then shows the checklist.
  fn run_restore(&mut self, file: PathBuf, sections: Vec<String>, merge: bool, password: String, window: &mut Window, cx: &mut Context<Self>) {
    if sections.is_empty() {
      window.push_notification(Notification::info(tr("No section is ticked, so nothing was restored.")), cx);
      return;
    }
    window.push_notification(Notification::info(tr("Restoring the backup…")), cx);
    cx.spawn_in(window, async move |this, cx| {
      let done = cx
        .background_spawn(async move {
          let args = RestoreArgs {
            merge: if merge { sections.clone() } else { Vec::new() },
            on_conflict: if merge { OnConflict::Keep } else { OnConflict::Replace },
            sections,
            ..RestoreArgs::default()
          };
          let password = (!password.is_empty()).then_some(password);
          run_engine(|env| backup::restore(env, &file, &args, password.as_deref()))
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| match done {
        Ok(done) => this.show_restore_checklist(done, window, cx),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Lists what is left to do after a restore, and offers to restart so the restored data is loaded, or to undo the restore.
  fn show_restore_checklist(&mut self, done: Restored, window: &mut Window, cx: &mut Context<Self>) {
    let muted = cx.theme().muted_foreground;
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, _| {
      let report = &done.report;
      let mut lines: Vec<String> = vec![trf("Restored {} section(s).", &[&report.restored.len()])];
      match done.secrets {
        "restored" => {
          lines.push(trf("Secrets: {} added, {} replaced, {} skipped.", &[&done.secrets_added, &done.secrets_replaced, &done.secrets_skipped.len()]))
        }
        "needs a password" => lines.push(tr("The secrets were not restored: no password was given.").to_owned()),
        _ => {}
      }
      for account in report.sign_in.iter().take(LISTED) {
        lines.push(trf("Sign in again: {account} (Settings → Git accounts).", &[&account]));
      }
      if let Some(trust) = &report.trust {
        lines.push(trf(
          "Review trust: {} project(s) and {} grant(s) were not applied; trust them again where you need to.",
          &[&trust.projects.len(), &trust.grants.len()],
        ));
      }
      for project in report.missing_projects.iter().take(LISTED) {
        let clone = project.remote_url.as_ref().map(|url| trf(" (clone from {url})", &[&url])).unwrap_or_default();
        lines.push(trf("Folder not found: {}{clone}.", &[&project.path.display(), &clone]));
      }
      if report.missing_projects.len() > LISTED {
        lines.push(trf("… and {} more folders that are not here.", &[&(report.missing_projects.len() - LISTED)]));
      }
      lines.push(tr("Language servers stay off until you enable them for a project.").to_owned());
      lines.push(tr("Restart the app to load the restored data; until then, changes you make can overwrite it.").to_owned());
      let undo = workspace.clone();
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("Backup restored")).p_5().child(
        v_flex()
          .gap_2()
          .child(
            v_flex()
              .id("restore-checklist")
              .max_h_64()
              .overflow_y_scrollbar()
              .gap_1()
              .children(lines.into_iter().map(|line| Label::new(line).text_size(FONT_SIZE_SM).text_color(muted))),
          )
          .child(
            h_flex()
              .gap_2()
              .justify_end()
              .child(Button::new("restore-later").label(tr("Later")).on_click(|_, window, cx| window.close_dialog(cx)))
              .child(Button::new("restore-undo").label(tr("Undo restore")).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                undo.update(cx, |this, cx| this.undo_restore_point(window, cx));
              }))
              .child(Button::new("restore-quit").primary().label(tr("Restart now")).on_click(|_, window, cx| {
                window.close_dialog(cx);
                // The app saves unsaved text of every window, then starts again with the restored data.
                crate::profiles::restart(cx);
              })),
          ),
      )
    });
  }

  /// Puts back what the last restore replaced, in the background.
  fn undo_restore_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    cx.spawn_in(window, async move |this, cx| {
      let undone = cx.background_spawn(async move { run_engine(backup::undo) }).await;
      let _ = this.update_in(cx, |_, window, cx| match undone {
        Ok(undone) => window.push_notification(
          Notification::success(trf("The restore was undone ({} file(s)). Restart the app to load what was put back.", &[&undone.files])),
          cx,
        ),
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }
}
