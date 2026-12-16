//! Renaming a project's repository, and applying its appearance settings.

use super::*;

impl Workspace {
  /// Asks the service, off the interface thread, whether the repository the active project's remote names has another name now.
  /// The answer is kept per project and shown in the project settings and on their button.
  pub(super) fn check_remote_rename(&mut self, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let accounts = self.settings.read(cx).accounts.clone();
    let service_root = root.clone();
    let work = cx.background_executor().spawn(async move {
      let url = ws_git::remote_url(&service_root)?;
      let (connection, repository) = accounts.for_remote(&url, &accounts.keychain())?;
      // A service that no longer knows the old name answers with an error: nothing to tell then.
      let name = ws_hosting::current_name(&connection, &repository).ok()?;
      if name.eq_ignore_ascii_case(&repository.name) {
        return None;
      }
      let new_url = ws_hosting::renamed_url(&url, &repository.name, &name)?;
      Some(RenamedRemote {
        service: connection.account.provider.label().into(),
        old_full_name: repository.full_name(),
        old_name: repository.name,
        new_name: name,
        new_url,
      })
    });
    cx.spawn(async move |this, cx| {
      let found = work.await;
      let _ = this.update(cx, |this, cx| {
        match &found {
          Some(renamed) => this.renamed_remotes.insert(root.clone(), renamed.clone()),
          None => this.renamed_remotes.remove(&root),
        };
        if let Some(settings) = &this.project_settings {
          settings.update(cx, |settings, cx| settings.set_renamed(found, cx));
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Points the remote at the repository's new address and, when the project was named like the old repository, names the project
  /// like the new one. The folder on disk is left alone.
  pub(super) fn sync_renamed_remote(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let Some(renamed) = self.renamed_remotes.get(&path).cloned() else { return };
    if let Err(message) = ws_git::set_remote_url(&path, &renamed.new_url) {
      window.push_notification(crate::failure(format!("Could not change the Git remote: {message}")), cx);
      return;
    }
    if let Some(project) = self.projects.projects.iter().find(|project| project.path == path).cloned() {
      if project.name().eq_ignore_ascii_case(&renamed.old_name) {
        self.projects.set_appearance(&path, &renamed.new_name, project.icon.as_deref(), project.color.as_deref());
        self.persist_projects();
      }
    }
    self.renamed_remotes.remove(&path);
    if self.projects.active.as_ref() == Some(&path) {
      self.refresh_after_change(cx);
    }
    window.push_notification(Notification::info(format!("Synced with the new repository name {}.", renamed.new_name)), cx);
    self.hide_terminal(window, cx);
  }

  /// The repository a project's remote names on a service one of the connected accounts serves.
  pub(super) fn hosted_repository(&self, path: &Path, cx: &App) -> Option<HostedRepository> {
    let url = ws_git::remote_url(path)?;
    let accounts = &self.settings.read(cx).accounts;
    accounts.items.iter().find_map(|account| {
      let repository = RepoRef::for_account(account, &url)?;
      Some(HostedRepository { service: account.provider.label().into(), full_name: repository.full_name(), name: repository.name })
    })
  }

  /// Asks before the repository is renamed on its service: it changes something for everyone who uses it, and it cannot be taken back
  /// from here.
  pub(super) fn confirm_repository_rename(&mut self, chosen: AppearanceChosen, window: &mut Window, cx: &mut Context<Self>) {
    let Some(hosted) = self.hosted_repository(&chosen.path, cx) else {
      // The account was disconnected since the page opened: the rest of the settings are still saved.
      let chosen = AppearanceChosen { rename_repository: false, ..chosen };
      self.apply_project_settings(chosen, None, window, cx);
      return;
    };
    let workspace = cx.entity();
    let (title, description) = (
      SharedString::from(format!("Rename the repository on {}?", hosted.service)),
      SharedString::from(format!(
        "{} will be renamed to {} on {}. Anyone who cloned it has to update their remote address; this project's remote is updated for you.",
        hosted.full_name,
        chosen.name.trim(),
        hosted.service
      )),
    );
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, chosen) = (workspace.clone(), chosen.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).width(px(460.)).confirm().ok_text("Rename").on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| this.rename_repository_then_save(chosen.clone(), window, cx));
          true
        },
      )
    });
  }

  /// Renames the repository on its service in the background; only when that worked are the settings applied, with the remote pointing
  /// at the new address. A refusal changes nothing.
  pub(super) fn rename_repository_then_save(&mut self, chosen: AppearanceChosen, window: &mut Window, cx: &mut Context<Self>) {
    let accounts = self.settings.read(cx).accounts.clone();
    let path = chosen.path.clone();
    let new_name = chosen.name.trim().to_string();
    let work = cx.background_executor().spawn(async move {
      let url = ws_git::remote_url(&path).ok_or("The project has no Git remote.")?;
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Accounts.")?;
      let name = ws_hosting::rename_repository(&connection, &repository, &new_name)?;
      let renamed = ws_hosting::renamed_url(&url, &repository.name, &name).ok_or("The remote address does not name the repository.")?;
      Ok::<_, String>(renamed)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| match result {
        Ok(url) => this.apply_project_settings(chosen, Some(url), window, cx),
        Err(message) => window.push_notification(crate::failure(format!("Could not rename the repository: {message}")), cx),
      });
    })
    .detach();
  }

  /// Saves what the settings view chose. `remote` is the new remote address when the repository was just renamed on its service;
  /// otherwise the address typed in the view, if it changed, is used. The remote is changed first: if that fails, nothing else is.
  pub(super) fn apply_project_settings(&mut self, chosen: AppearanceChosen, remote: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    let remote = remote.or_else(|| chosen.remote.clone());
    if let Some(url) = &remote {
      if let Err(message) = ws_git::set_remote_url(&chosen.path, url) {
        window.push_notification(crate::failure(format!("Could not change the Git remote: {message}")), cx);
        return;
      }
    }
    let mut path = chosen.path.clone();
    if chosen.rename_folder {
      match self.rename_project_folder(&chosen.path, chosen.name.trim(), cx) {
        Ok(moved) => path = moved,
        Err(message) => {
          window.push_notification(crate::failure(format!("Could not rename the folder: {message}")), cx);
          return;
        }
      }
    }
    self.projects.set_appearance(&path, &chosen.name, chosen.icon.as_deref(), chosen.color.as_deref());
    self.persist_projects();
    if chosen.rename_folder {
      self.clear_project_scripts(&chosen.path, cx);
      self.terminal_tabs.remove(&chosen.path);
      self.retained.forget(&chosen.path);
    }
    if self.projects.active.as_ref() == Some(&path) {
      self.refresh_after_change(cx);
      if chosen.rename_folder {
        self.ensure_terminal(window, cx);
      }
    }
    window.push_notification(
      Notification::info(if chosen.rename_repository { "Project settings saved and the repository renamed." } else { "Project settings saved." }),
      cx,
    );
    self.hide_terminal(window, cx);
  }
}
