//! The reflog viewer and the commit signing and hooks dialog.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::radio::Radio;
use ws_git::{Hook, ReflogEntry, Signing, SigningFormat};

/// The form that edits how the open repository signs commits, with the hooks it runs.
struct PolicyForm {
  root: PathBuf,
  signing: Signing,
  key: Entity<InputState>,
  hooks: Vec<Hook>,
  /// What the service says about the checked-out branch, filled in once it answered.
  protection: Option<SharedString>,
  /// The results of the health checks, once asked for.
  findings: Vec<ws_git::Finding>,
  _protection: Option<Task<()>>,
  _health: Option<Task<()>>,
}

// Saving the form and reading what it shows.
impl PolicyForm {
  /// Ask the service how the branch is protected, off the interface thread.
  fn load_protection(&mut self, accounts: ws_hosting::Accounts, url: String, branch: String, cx: &mut Context<Self>) {
    self.protection = Some(trf("Asking about {branch}…", &[&branch]).into());
    let work = cx.background_executor().spawn(async move {
      let Some((connection, repository)) = accounts.for_remote(&url, &accounts.keychain()) else {
        return trf("No connected account can say how {branch} is protected.", &[&branch]);
      };
      match ws_hosting::branch_protection(&connection, &repository, &branch) {
        Ok(Some(found)) if found.protected && found.rules.is_empty() => trf("{branch} is protected.", &[&branch]),
        Ok(Some(found)) if found.protected => trf("{branch} is protected. {}", &[&branch, &(found.rules.join(" "))]),
        Ok(Some(_)) => trf("{branch} is not protected.", &[&branch]),
        Ok(None) => trf("The service does not say how {branch} is protected.", &[&branch]),
        Err(error) => error.user_message(),
      }
    });
    self._protection = Some(cx.spawn(async move |this, cx| {
      let text = work.await;
      let _ = this.update(cx, |this, cx| {
        this.protection = Some(text.into());
        cx.notify();
      });
    }));
  }

  /// Turn a hook on or off and read the list again.
  fn toggle_hook(&mut self, name: &str, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(error) = ws_git::set_hook_enabled(&self.root, name, enabled) {
      window.push_notification(crate::failure(error), cx);
    }
    self.hooks = ws_git::hooks(&self.root).unwrap_or_default();
    cx.notify();
  }

  /// Run the health checks in the background.
  fn check_health(&mut self, cx: &mut Context<Self>) {
    let root = self.root.clone();
    let work = cx.background_executor().spawn(async move { ws_git::repository_health(&root) });
    self._health = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.findings = result.unwrap_or_else(|error| vec![ws_git::Finding { healthy: false, text: error }]);
        cx.notify();
      });
    }));
  }

  /// Write the choices into the repository's configuration and close the dialog.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let mut signing = self.signing.clone();
    let key = self.key.read(cx).value().trim().to_string();
    signing.key = (!key.is_empty()).then_some(key);
    match ws_git::set_signing(&self.root, &signing) {
      Ok(()) => window.close_dialog(cx),
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }
}

// The dialog body.
impl Render for PolicyForm {
  /// Show the signing switch, the key and its kind, and the hooks Git would run.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let formats = [("gpg", tr("GPG"), SigningFormat::Gpg), ("ssh", tr("SSH"), SigningFormat::Ssh), ("x509", "X.509", SigningFormat::X509)];
    let hooks: Vec<_> = self
      .hooks
      .iter()
      .map(|hook| {
        let note = if hook.executable { "" } else { tr("not executable, so Git skips it") };
        let name = hook.name.clone();
        h_flex()
          .gap_2()
          .child(Label::new(hook.name.clone()))
          .child(div().flex_1().child(Label::new(note).text_size(FONT_SIZE_SM).text_color(muted)))
          .child(
            Switch::new(SharedString::from(format!("hook-{}", hook.name)))
              .accessibility_label(trf("Run the {} hook", &[&hook.name]))
              .checked(hook.executable)
              .on_click(cx.listener(move |this, value: &bool, window, cx| this.toggle_hook(&name, *value, window, cx))),
          )
      })
      .collect();
    let findings = self.findings.iter().map(|finding| {
      let color = if finding.healthy { muted } else { cx.theme().danger };
      Label::new(format!("{} {}", if finding.healthy { "✓" } else { "!" }, finding.text)).text_color(color)
    });
    v_flex()
      .gap_3()
      .child(h_flex().justify_between().child(Label::new(tr("Sign commits"))).child(
        Switch::new("sign-commits").accessibility_label(tr("Sign commits")).checked(self.signing.enabled).on_change(cx.listener(
          |this, value, _, cx| {
            this.signing.enabled = *value;
            cx.notify();
          },
        )),
      ))
      .child(h_flex().gap_4().children(formats.map(|(id, label, format)| {
        Radio::new(id).label(label).checked(self.signing.format == format).on_change(cx.listener(move |this, _, _, cx| {
          this.signing.format = format;
          cx.notify();
        }))
      })))
      .child(crate::components::soft_input(&self.key, cx))
      .child(
        Label::new(tr("A key id for GPG, or the path of a public key for SSH. Empty uses the key of your own Git settings."))
          .text_size(FONT_SIZE_SM)
          .text_color(muted),
      )
      .child(Label::new(tr("Hooks")).font_weight(FontWeight::SEMIBOLD))
      .children(hooks)
      .when(self.hooks.is_empty(), |column| column.child(Label::new(tr("This repository has no hooks.")).text_color(muted)))
      .children(self.protection.clone().map(|text| {
        v_flex().gap_1().child(Label::new(tr("Branch protection")).font_weight(FontWeight::SEMIBOLD)).child(Label::new(text).text_color(muted))
      }))
      .child(
        h_flex()
          .justify_between()
          .child(Label::new(tr("Repository health")).font_weight(FontWeight::SEMIBOLD))
          .child(Button::new("check-health").small().label(tr("Check")).on_click(cx.listener(|this, _, _, cx| this.check_health(cx)))),
      )
      .children(findings)
      .child(
        h_flex()
          .justify_end()
          .child(Button::new("save-signing").primary().label(tr("Save")).on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))),
      )
  }
}

// The commands that open these dialogs.
impl Workspace {
  /// Read the reflog away from the interface thread and show it.
  pub(super) fn show_reflog(&mut self, _: &crate::ShowReflog, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("Open a Git project to see its reflog.")), cx);
      return;
    };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::reflog(&root) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        // The project may have changed while the log was read.
        if this.projects.active.as_ref() != Some(&root) {
          return;
        }
        match result {
          Ok(entries) => this.open_reflog_dialog(root, entries, window, cx),
          Err(error) => window.push_notification(crate::failure(error), cx),
        }
      });
    })
    .detach();
  }

  /// List where HEAD has been; an entry can get a branch, which is how a lost commit comes back.
  fn open_reflog_dialog(&mut self, root: PathBuf, entries: Vec<ReflogEntry>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity().downgrade();
    let entries = Rc::new(entries);
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = entries.iter().enumerate().map(|(position, entry)| {
        let short: String = entry.id.chars().take(7).collect();
        let when = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(entry.time.max(0) as u64));
        let lost = match entry.lost {
          0 => String::new(),
          1 => tr(" · 1 commit not on this branch").to_string(),
          count => trf(" · {count} commits not on this branch", &[&count]),
        };
        let (workspace, root, id) = (workspace.clone(), root.clone(), entry.id.clone());
        h_flex()
          .gap_3()
          .py_1()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(entry.message.clone()).whitespace_nowrap().overflow_hidden().text_ellipsis())
              .child(Label::new(trf("{short} · {when}{lost}", &[&short, &when, &lost])).text_size(FONT_SIZE_SM).text_color(muted)),
          )
          // Shows what a branch here would bring back, before anything is made.
          .when(entry.lost > 0, |row| {
            let (workspace, root, id) = (workspace.clone(), root.clone(), id.clone());
            row.child(Button::new(("reflog-preview", position)).ghost().small().label(tr("Preview")).on_click(move |_, window, cx| {
              window.close_dialog(cx);
              let (root, id) = (root.clone(), id.clone());
              let _ = workspace.update(cx, |this, cx| this.preview_recovery(root, id, window, cx));
            }))
          })
          // A reflog has no stable key of its own: the same commit appears many times.
          .child(Button::new(("reflog-branch", position)).small().label(tr("Branch…")).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let (root, id) = (root.clone(), id.clone());
            let _ = workspace.update(cx, |this, cx| this.branch_from_reflog(root, id, window, cx));
          }))
      });
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("Reflog")).width(crate::components::MODAL_WIDE).p_5().child(
        v_flex()
          .id("reflog")
          .max_h_96()
          .overflow_y_scroll()
          .children(rows)
          .when(entries.is_empty(), |list| list.child(Label::new(tr("HEAD has not moved yet.")).text_color(muted))),
      )
    });
  }

  /// List the commits a branch at a reflog entry would bring back, with the button that makes it.
  fn preview_recovery(&mut self, root: PathBuf, id: String, window: &mut Window, cx: &mut Context<Self>) {
    // Walking the history can take long, so the dialog opens once the commits are read.
    let work = cx.background_executor().spawn({
      let (root, id) = (root.clone(), id.clone());
      async move { ws_git::lost_commits(&root, &id, ws_git::REFLOG_LIMIT) }
    });
    cx.spawn_in(window, async move |this, cx| {
      let commits = work.await;
      let _ = this.update_in(cx, |this, window, cx| match commits {
        Ok(commits) => this.show_recovery(root, id, Rc::new(commits), window, cx),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }

  /// The dialog that lists what a branch at `id` brings back.
  fn show_recovery(&mut self, root: PathBuf, id: String, commits: Rc<Vec<ws_git::CommitInfo>>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity().downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = commits.iter().map(|commit| {
        v_flex()
          .py_1()
          .child(Label::new(commit.summary.clone()).whitespace_nowrap().overflow_hidden().text_ellipsis())
          .child(Label::new(format!("{} · {}", commit.short, commit.author)).text_size(FONT_SIZE_SM).text_color(muted))
      });
      let (workspace, root, id) = (workspace.clone(), root.clone(), id.clone());
      dialog.centered_modal().title(tr("A branch here brings back")).p_5().child(
        v_flex().gap_3().child(v_flex().id("recovery-preview").max_h_80().overflow_y_scroll().children(rows)).child(
          Button::new("recovery-branch").primary().small().label(tr("Create Branch…")).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let (root, id) = (root.clone(), id.clone());
            let _ = workspace.update(cx, |this, cx| this.branch_from_reflog(root, id, window, cx));
          }),
        ),
      )
    });
  }

  /// Ask for a name, then make a branch at the chosen commit and switch to it.
  fn branch_from_reflog(&mut self, root: PathBuf, id: String, window: &mut Window, cx: &mut Context<Self>) {
    let short: String = id.chars().take(7).collect();
    self.ask_name(
      trf("Create a branch at {short}", &[&short]),
      tr("Branch name"),
      tr("Press Enter to create the branch and switch to it. Uncommitted changes come along when they do not collide."),
      "",
      window,
      cx,
      move |this, name, window, cx| {
        ws_git::branch_from_commit(&root, &id, name)?;
        this.load_history(cx);
        this.refresh_after_change(cx);
        window.push_notification(Notification::info(trf("Switched to {} at {short}.", &[&name.trim(), &short])), cx);
        Ok(())
      },
    );
  }

  /// Show how the open repository signs commits and which hooks it has.
  pub(super) fn show_git_policy(&mut self, _: &crate::ShowGitPolicy, window: &mut Window, cx: &mut Context<Self>) {
    let loaded = self
      .projects
      .active
      .clone()
      .ok_or_else(|| tr("Open a Git project first.").to_string())
      .and_then(|root| Ok((ws_git::signing(&root)?, ws_git::hooks(&root)?, root)));
    let (signing, hooks, root) = match loaded {
      Ok(loaded) => loaded,
      Err(error) => return window.push_notification(crate::failure(error), cx),
    };
    let key =
      cx.new(|cx| InputState::new(window, cx).placeholder(tr("Signing key (optional)")).default_value(signing.key.clone().unwrap_or_default()));
    let form = cx.new(|_| PolicyForm { root, signing, key, hooks, protection: None, findings: Vec::new(), _protection: None, _health: None });
    // The branch's protection is the service's to say, when the repository is on a connected account.
    if let (Some((url, _)), Some(branch)) = (self.hosted_remote(cx), self.git.as_ref().map(|git| git.branch.clone())) {
      let accounts = self.settings.read(cx).accounts.clone();
      form.update(cx, |form, cx| form.load_protection(accounts, url, branch.to_string(), cx));
    }
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("Signing, hooks and health")).p_5().child(form.clone()));
  }

  /// List the failures that were shown. Each can be dismissed, and all of them cleared; the list outlives restarts.
  pub(super) fn show_notifications(&mut self, _: &crate::ShowNotifications, window: &mut Window, cx: &mut Context<Self>) {
    window.open_dialog(cx, move |dialog, _, cx| {
      dialog.centered_modal().title(tr("Notifications")).width(crate::components::MODAL_WIDE).p_5().child(notifications_body(cx))
    });
  }

  /// Open the workflow runs of the repository, when a connected account serves it.
  pub(super) fn show_workflow_runs(&mut self, _: &crate::ShowWorkflowRuns, window: &mut Window, cx: &mut Context<Self>) {
    let Some((url, _)) = self.hosted_remote(cx) else {
      window.push_notification(crate::failure(tr("This project has no repository on a connected account.")), cx);
      return;
    };
    let accounts = self.settings.read(cx).accounts.clone();
    let view = cx.new(|cx| crate::workflow_runs::WorkflowRuns::new(accounts, url, cx));
    window.open_dialog(cx, move |dialog, _, _| {
      dialog.centered_modal().title(tr("Workflow runs")).width(crate::components::MODAL_WIDE).p_5().child(view.clone())
    });
  }

  /// Open the custom color editor.
  pub(super) fn edit_theme_colors(&mut self, _: &crate::EditThemeColors, window: &mut Window, cx: &mut Context<Self>) {
    let settings = self.settings.clone();
    let view = cx.new(|cx| crate::theme_editor::ThemeEditor::new(settings, window, cx));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("Custom colors")).p_5().child(view.clone()));
  }

  /// Open the editor in which a command's keys are searched, changed and checked for conflicts.
  pub(super) fn edit_shortcuts(&mut self, _: &crate::EditShortcuts, window: &mut Window, cx: &mut Context<Self>) {
    let view = cx.new(|cx| crate::shortcut_editor::ShortcutEditor::new(window, cx));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(tr("Edit keyboard shortcuts")).p_5().child(view.clone()));
  }

  /// Lists the packages of the open project, found by reading manifests off the interface thread, and shows the chosen one in the
  /// Explorer.
  pub(super) fn show_packages(&mut self, _: &crate::ShowPackages, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    let scan_root = root.clone();
    let task = cx.background_executor().spawn(async move { ws_index::packages::discover(&scan_root) });
    cx.spawn_in(window, async move |this, cx| {
      let packages = task.await;
      let _ = this.update_in(cx, |_, window, cx| {
        if packages.is_empty() {
          window.push_notification(Notification::info(tr("No package manifests (Cargo.toml, package.json, pyproject.toml, go.mod) were found.")), cx);
          return;
        }
        let workspace = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
          let muted = cx.theme().muted_foreground;
          let rows = packages.iter().map(|package| {
            let (workspace, root, folder) = (workspace.clone(), root.clone(), root.join(&package.path));
            let place = if package.path.as_os_str().is_empty() { ".".to_string() } else { package.path.display().to_string() };
            Button::new(SharedString::from(format!("package-{place}")))
              .ghost()
              .w_full()
              .justify_start()
              .child(
                h_flex()
                  .gap_2()
                  .child(Label::new(package.name.clone()))
                  .child(Label::new(place).text_size(crate::theme::FONT_SIZE_SM).text_color(muted))
                  // The packages of this repository it uses.
                  .when(!package.dependencies.is_empty(), |row| {
                    row.child(
                      Label::new(trf("uses {}", &[&(package.dependencies.join(", "))])).text_size(crate::theme::FONT_SIZE_SM).text_color(muted),
                    )
                  }),
              )
              .on_click(move |_, window, cx| {
                let (root, folder) = (root.clone(), folder.clone());
                let _ = workspace.update(cx, |this, cx| {
                  this.sidebar_tab = SidebarTab::Explorer;
                  this.show_explorer_entry(&root, folder, ScrollStrategy::Center, cx);
                });
                window.close_dialog(cx);
              })
          });
          dialog
            .text_size(crate::theme::FONT_SIZE)
            .centered_modal()
            .title(tr("Go to package"))
            .p_5()
            .child(v_flex().id("packages").max_h_96().overflow_y_scroll().children(rows))
        });
      });
    })
    .detach();
  }

  /// Asks for a pull request number, then opens its review: reviewers, checks and the three verdicts.
  pub(super) fn review_pull_request(&mut self, _: &crate::ReviewPullRequest, window: &mut Window, cx: &mut Context<Self>) {
    let Some((url, _)) = self.hosted_remote(cx) else {
      window.push_notification(crate::failure(tr("This project has no repository on a connected account.")), cx);
      return;
    };
    let accounts = self.settings.read(cx).accounts.clone();
    self.ask_name(
      tr("Review pull request"),
      tr("Pull request number"),
      tr("Enter the number, for example 42."),
      "",
      window,
      cx,
      move |_, text, window, cx| {
        let number: u64 =
          text.trim().trim_start_matches('#').parse().map_err(|_| tr("Enter the pull request number, for example 42.").to_string())?;
        let view = cx.new(|cx| crate::pull_request_review::PullRequestReview::new(accounts.clone(), url.clone(), number, window, cx));
        // The number dialog closes after this returns; the review opens on the next turn so it is not closed with it.
        window.defer(cx, move |window, cx| {
          window.open_dialog(cx, move |dialog, _, _| {
            dialog.centered_modal().title(trf("Pull request #{number}", &[&number])).width(crate::components::MODAL_WIDE).p_5().child(view.clone())
          });
        });
        Ok(())
      },
    );
  }

  /// Writes the project list to a file chosen by the user. Home paths become `~/…` and clone addresses lose any credentials, so the
  /// file can be shared; nothing is written until a destination is chosen.
  pub(super) fn export_workspace(&mut self, _: &crate::ExportWorkspace, window: &mut Window, cx: &mut Context<Self>) {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let text = ws_storage::export_workspace(&self.projects, &home);
    let folder = home.clone();
    let selected = cx.prompt_for_new_path(&folder, Some("workspace.json"));
    cx.spawn_in(window, async move |_, cx| {
      let Ok(Ok(Some(destination))) = selected.await else { return };
      let written = cx.background_spawn(async move { std::fs::write(destination, text) }).await;
      let _ = cx.update(|window, cx| match written {
        Ok(()) => window.push_notification(Notification::success(tr("The workspace was exported.")), cx),
        Err(error) => window.push_notification(crate::failure(trf("Could not write the workspace file: {error}", &[&error])), cx),
      });
    })
    .detach();
  }

  /// Adds the projects of an exported workspace file that are not in the list yet. A project whose folder is not on this machine is
  /// added too, so the project page can offer to clone or relocate it; the notification says how many.
  pub(super) fn import_workspace(&mut self, _: &crate::ImportWorkspace, window: &mut Window, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(file) = paths.into_iter().next() else { return };
      let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
      let read = cx
        .background_spawn(async move {
          // A workspace file is small; anything large is not one.
          if std::fs::metadata(&file).map_err(|error| error.to_string())?.len() > 4 << 20 {
            return Err(tr("This file is too large to be a workspace file.").to_string());
          }
          let text = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
          ws_storage::import_workspace(&text, &home)
        })
        .await;
      let _ = this.update_in(cx, |this, window, cx| match read {
        Ok(imported) => {
          let before = this.projects.projects.len();
          for category in imported.list.categories {
            if !this.projects.categories.iter().any(|known| known.id == category.id) {
              this.projects.categories.push(category);
            }
          }
          for project in imported.list.projects {
            if !this.projects.projects.iter().any(|known| known.path == project.path) {
              this.projects.projects.push(project);
            }
          }
          this.persist_projects(cx);
          let added = this.projects.projects.len() - before;
          let note =
            if imported.missing.is_empty() { String::new() } else { trf(" {} of the folders are not on this machine.", &[&imported.missing.len()]) };
          window.push_notification(Notification::success(trf("Added {added} project(s).{note}", &[&added, &note])), cx);
          cx.notify();
        }
        Err(message) => window.push_notification(crate::failure(message), cx),
      });
    })
    .detach();
  }

  /// Asks for the new name, has the language server work out the edits, and shows what would change in each file. The files are
  /// written only after the user presses Apply, and only if none of them changed meanwhile.
  pub(super) fn rename_symbol(&mut self, _: &crate::RenameSymbol, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    if editor.read(cx).active_file().is_none() {
      window.push_notification(Notification::info(tr("Open a source file and put the cursor on a symbol to rename it.")), cx);
      return;
    }
    self.ask_name(
      tr("Rename symbol"),
      tr("New name"),
      tr("The language server renames every use in the project."),
      "",
      window,
      cx,
      move |this, name, window, cx| {
        let name = name.trim().to_owned();
        if name.is_empty() || name.chars().any(char::is_whitespace) {
          return Err(tr("A name has no spaces and is not empty.").into());
        }
        let request = editor.read(cx).request_rename(&name, cx)?;
        let editor = editor.clone();
        let project = this.projects.active.clone();
        this.references_task = Some(cx.spawn_in(window, async move |this, cx| {
          let result = request.await;
          let _ = this.update_in(cx, |this, window, cx| {
            if this.projects.active != project {
              return;
            }
            match result {
              Ok(plan) if plan.previews.is_empty() => window.push_notification(Notification::info(tr("Nothing needs to change.")), cx),
              Ok(plan) => this.preview_rename(editor, plan, window, cx),
              Err(message) => window.push_notification(crate::failure(message), cx),
            }
          });
        }));
        Ok(())
      },
    );
  }

  /// Lists the files a rename changes with how many edits each gets, and applies them on confirmation.
  fn preview_rename(&mut self, editor: Entity<EditorPanel>, plan: crate::editor::RenamePlan, window: &mut Window, cx: &mut Context<Self>) {
    let plan = std::rc::Rc::new(plan);
    let root = self.projects.active.clone().unwrap_or_default();
    let total: usize = plan.previews.iter().map(|preview| preview.count).sum();
    let shown = plan.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = shown.previews.iter().map(|preview| {
        let name = preview.path.strip_prefix(&root).unwrap_or(&preview.path).display().to_string();
        h_flex()
          .justify_between()
          .child(Label::new(name))
          .child(Label::new(trf("{} edit(s)", &[&preview.count])).text_size(crate::theme::FONT_SIZE_SM).text_color(muted))
      });
      let (editor, plan) = (editor.clone(), shown.clone());
      dialog
        .centered_modal()
        .title(trf("Rename: {total} edit(s) in {} file(s)", &[&total, &shown.previews.len()]))
        .p_5()
        .child(v_flex().gap_2().id("rename-files").max_h_96().overflow_y_scroll().children(rows))
        .child(Button::new("apply-rename").label(tr("Apply")).on_click(move |_, window, cx| {
          let applied = editor.update(cx, |editor, cx| editor.apply_rename(&plan, window, cx));
          window.close_dialog(cx);
          match applied {
            Ok(()) => window.push_notification(Notification::success(tr("The symbol was renamed. Review the changes before committing.")), cx),
            Err(message) => window.push_notification(crate::failure(message), cx),
          }
        }))
    });
  }

  /// Asks for `NAME=value` and stores it in the active environment profile of the open project. Names that carry credentials are
  /// refused: secrets go through the Secrets page, where they are granted per project and kind of process.
  pub(super) fn set_environment_variable(&mut self, _: &crate::SetEnvironmentVariable, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().map(|root| Self::trust_key(&root)) else { return };
    let (_, active) = ws_storage::Environments::load(&ws_storage::Environments::default_path()).profile_names(&root);
    self.ask_name(
      trf("Set a variable in \"{active}\"", &[&active]),
      tr("NAME=value"),
      tr("New shells and scripts of this project get it. Secrets belong on the Secrets page."),
      "",
      window,
      cx,
      move |_, text, window, cx| {
        let (name, value) = text.split_once('=').ok_or(tr("Write NAME=value."))?;
        let name = name.trim();
        if ws_terminal::is_credential_name(name) {
          return Err(trf("{name} looks like a credential. Add it on the Secrets page and grant it to this project instead.", &[&name]));
        }
        let path = ws_storage::Environments::default_path();
        let mut environments = ws_storage::Environments::load(&path);
        let (_, active) = environments.profile_names(&root);
        environments.set(&root, &active, name, value)?;
        environments.save(&path).map_err(|error| trf("Could not save the environment: {error}", &[&error]))?;
        window.push_notification(
          Notification::success(trf("{name} is set in \"{active}\". Open shells keep what they started with.", &[&name, &active])),
          cx,
        );
        Ok(())
      },
    );
  }

  /// Asks for a profile name and makes it the open project's active environment; a new name starts an empty profile.
  pub(super) fn switch_environment(&mut self, _: &crate::SwitchEnvironment, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().map(|root| Self::trust_key(&root)) else { return };
    let (names, active) = ws_storage::Environments::load(&ws_storage::Environments::default_path()).profile_names(&root);
    let known =
      if names.is_empty() { tr("No profiles yet.").to_string() } else { trf("Profiles: {}. Active: {active}.", &[&(names.join(", ")), &active]) };
    let muted = cx.theme().muted_foreground;
    self.ask_name_with(
      tr("Switch environment profile"),
      tr("development, staging…"),
      tr("A name that does not exist yet creates an empty profile."),
      &active,
      move |_, _| Some(Label::new(known.clone()).text_size(crate::theme::FONT_SIZE_SM).text_color(muted).into_any_element()),
      window,
      cx,
      move |_, text, window, cx| {
        let profile = text.trim();
        let path = ws_storage::Environments::default_path();
        let mut environments = ws_storage::Environments::load(&path);
        environments.activate(&root, profile)?;
        environments.save(&path).map_err(|error| trf("Could not save the environment: {error}", &[&error]))?;
        window.push_notification(Notification::success(trf("The environment \"{profile}\" is active for new shells and scripts.", &[&profile])), cx);
        Ok(())
      },
    );
  }

  /// Asks for a text and lists the commits whose message mentions it.
  pub(super) fn search_commit_messages(&mut self, _: &crate::SearchCommitMessages, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_commit_search(ws_git::SearchKind::Message, window, cx);
  }

  /// Asks for a text and lists the commits that added or removed it.
  pub(super) fn search_commit_changes(&mut self, _: &crate::SearchCommitChanges, window: &mut Window, cx: &mut Context<Self>) {
    self.ask_commit_search(ws_git::SearchKind::Content, window, cx);
  }

  /// Asks what to look for, searches away from the interface thread and shows the commits found.
  fn ask_commit_search(&mut self, kind: ws_git::SearchKind, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("Open a Git project to search its history.")), cx);
      return;
    };
    let (title, hint) = match kind {
      ws_git::SearchKind::Message => (tr("Search commit messages"), tr("Text in a message")),
      ws_git::SearchKind::Content => (tr("Search commit changes"), tr("Text that was added or removed")),
    };
    self.ask_name(
      title,
      hint,
      tr("The text is matched as written, in every branch. At most 100 commits are shown."),
      "",
      window,
      cx,
      move |_, text, window, cx| {
        let (root, query) = (root.clone(), text.trim().to_owned());
        if query.is_empty() {
          return Err(tr("Write what to look for.").into());
        }
        let work = cx.background_executor().spawn({
          let (root, query) = (root.clone(), query.clone());
          async move { ws_git::search_commits(&root, &query, kind) }
        });
        cx.spawn_in(window, async move |this, cx| {
          let result = work.await;
          let _ = this.update_in(cx, |this, window, cx| {
            // The project may have changed while the history was searched.
            if this.projects.active.as_ref() != Some(&root) {
              return;
            }
            match result {
              Ok(found) => this.open_commit_search_dialog(root, query, found, window, cx),
              Err(error) => window.push_notification(crate::failure(error), cx),
            }
          });
        })
        .detach();
        Ok(())
      },
    );
  }

  /// Lists the commits a search found; each can get a branch, which is how an old state is looked at.
  fn open_commit_search_dialog(
    &mut self,
    root: PathBuf,
    query: String,
    found: Vec<ws_git::FoundCommit>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let workspace = cx.entity().downgrade();
    let found = Rc::new(found);
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = found.iter().map(|commit| {
        let short: String = commit.id.chars().take(7).collect();
        let when = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(commit.time.max(0) as u64));
        let (workspace, root, id) = (workspace.clone(), root.clone(), commit.id.clone());
        h_flex()
          .gap_3()
          .py_1()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(commit.summary.clone()).whitespace_nowrap().overflow_hidden().text_ellipsis())
              .child(Label::new(trf("{short} · {} · {when}", &[&short, &commit.author, &when])).text_size(FONT_SIZE_SM).text_color(muted)),
          )
          // A commit id is unique, so it names the row.
          .child(Button::new(SharedString::from(format!("found-branch-{}", commit.id))).small().label(tr("Branch…")).on_click(
            move |_, window, cx| {
              window.close_dialog(cx);
              let (root, id) = (root.clone(), id.clone());
              let _ = workspace.update(cx, |this, cx| this.branch_from_reflog(root, id, window, cx));
            },
          ))
      });
      dialog
        .text_size(crate::theme::FONT_SIZE)
        .centered_modal()
        .title(trf("Commits for \"{query}\"", &[&query]))
        .width(crate::components::MODAL_WIDE)
        .p_5()
        .child(
          v_flex()
            .id("commit-search")
            .max_h_96()
            .overflow_y_scroll()
            .children(rows)
            .when(found.is_empty(), |list| list.child(Label::new(tr("No commit matches.")).text_color(muted))),
        )
    });
  }

  /// Lists the submodules and where each stands, with a button that brings them to the recorded commits.
  pub(super) fn show_submodules(&mut self, _: &crate::ShowSubmodules, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("Open a Git project to see its submodules.")), cx);
      return;
    };
    let listed = match ws_git::submodules(&root) {
      Ok(listed) => listed,
      Err(error) => return window.push_notification(crate::failure(error), cx),
    };
    let workspace = cx.entity().downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = listed.iter().map(|module| {
        let state = match module.state {
          ws_git::SubmoduleState::Missing => tr("not cloned yet"),
          ws_git::SubmoduleState::Clean => tr("at the recorded commit"),
          ws_git::SubmoduleState::Moved => tr("at another commit than recorded"),
          ws_git::SubmoduleState::Dirty => tr("has uncommitted changes"),
        };
        v_flex()
          .py_1()
          .child(Label::new(module.path.clone()))
          .child(Label::new(trf("{state} · {}", &[&state, &module.url])).text_size(FONT_SIZE_SM).text_color(muted))
      });
      let (workspace, root) = (workspace.clone(), root.clone());
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("Submodules")).p_5().child(
        v_flex()
          .gap_2()
          .children(rows)
          .when(listed.is_empty(), |list| list.child(Label::new(tr("This repository has no submodules.")).text_color(muted)))
          .when(!listed.is_empty(), |list| {
            list.child(h_flex().justify_end().child(Button::new("update-submodules").primary().label(tr("Update")).on_click(move |_, window, cx| {
              window.close_dialog(cx);
              let (workspace, root) = (workspace.clone(), root.clone());
              let work = cx.background_executor().spawn({
                let root = root.clone();
                async move { ws_git::update_submodules(&root) }
              });
              window
                .spawn(cx, async move |cx| {
                  let result = work.await;
                  let _ = workspace.update_in(cx, |this, window, cx| {
                    match result {
                      Ok(()) => window.push_notification(Notification::success(tr("Submodules are at their recorded commits.")), cx),
                      Err(error) => window.push_notification(crate::failure(error), cx),
                    }
                    this.refresh_after_change(cx);
                  });
                })
                .detach();
            })))
          }),
      )
    });
  }

  /// Asks for a name, has the language server search the whole project for it, and lists what it found; choosing one opens it.
  pub(super) fn go_to_symbol_in_project(&mut self, _: &crate::GoToSymbolInProject, window: &mut Window, cx: &mut Context<Self>) {
    let editor = self.focused_editor(window, cx);
    self.ask_name(
      tr("Go to symbol in project"),
      tr("Part of a name"),
      tr("The language server looks through the whole project."),
      "",
      window,
      cx,
      move |this, query, window, cx| {
        let request = editor.read(cx).request_workspace_symbols(query.trim(), cx)?;
        let project = this.projects.active.clone();
        this.references_task = Some(cx.spawn_in(window, async move |this, cx| {
          let result = request.await;
          let _ = this.update_in(cx, |this, window, cx| {
            if this.projects.active != project {
              return;
            }
            match result {
              Ok(found) if found.is_empty() => window.push_notification(Notification::info(tr("No symbol matches.")), cx),
              Ok(found) => {
                let targets = found
                  .into_iter()
                  .map(|symbol| {
                    let place = display_path(&symbol.path);
                    let label = match &symbol.container {
                      Some(container) => trf("{}  ({container}) · {place}:{}", &[&symbol.name, &container, &place, &(symbol.line + 1)]),
                      None => trf("{} · {place}:{}", &[&symbol.name, &place, &(symbol.line + 1)]),
                    };
                    let start = gpui_kit::component::input::Position::new(symbol.line, symbol.column);
                    (SharedString::from(label), OpenLocation { path: symbol.path, start, end: start })
                  })
                  .collect();
                this.open_location_picker(tr("Symbols"), targets, window, cx);
              }
              Err(message) => window.push_notification(crate::failure(message), cx),
            }
          });
        }));
        Ok(())
      },
    );
  }
}

/// The log of failures that were shown: each entry with its age and a way to dismiss it, and a button that clears them all. It is
/// drawn again from the log on every change, so the place of an entry is its identity.
pub(super) fn notifications_body(cx: &App) -> impl IntoElement {
  let theme = cx.theme();
  let muted = theme.muted_foreground;
  let line = crate::theme::colors(cx).border;
  let notices = crate::notification_log::notices();
  let count = notices.len();
  let empty = notices.is_empty();
  // One entry: a mark, the message cut after two lines, its age, and a small cross that shows on hover to dismiss it.
  let rows = notices.into_iter().enumerate().map(|(position, notice)| {
    let when = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(notice.time));
    h_flex()
      .id(("notice", position))
      .group("notice")
      .gap_2()
      .px_3()
      .py_1p5()
      .items_start()
      .border_b_1()
      .border_color(line)
      .child(Icon::empty().path("icons/circle-alert.svg").size_3p5().flex_none().mt_0p5().text_color(muted))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_0p5()
          .child(div().text_xs().line_clamp(2).child(notice.message))
          .child(div().text_xs().text_color(muted.opacity(0.7)).child(when)),
      )
      .child(
        Button::new(("dismiss-notice", position))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/x.svg").text_color(muted))
          .tooltip(tr("Dismiss"))
          .on_click(move |_, window, _| {
            crate::notification_log::dismiss(Some(position));
            window.refresh();
          }),
      )
  });
  v_flex()
    .w_full()
    // The title with the number of entries, and the way to clear them all.
    .child(
      h_flex()
        .px_3()
        .py_2()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(line)
        .child(
          h_flex()
            .gap_2()
            .items_center()
            .child(Label::new(tr("Notifications")).font_weight(FontWeight::SEMIBOLD))
            .when(!empty, |title| title.child(Label::new(count.to_string()).text_color(muted))),
        )
        .child(Button::new("clear-notices").ghost().xsmall().label(tr("Clear all")).disabled(empty).on_click(|_, window, _| {
          crate::notification_log::dismiss(None);
          window.refresh();
        })),
    )
    .child(v_flex().id("notices").max_h(rems(22.)).overflow_y_scroll().children(rows))
    .when(empty, |body| {
      body.child(
        v_flex()
          .py_8()
          .gap_2()
          .items_center()
          .child(Icon::empty().path("icons/inbox.svg").size_6().text_color(muted))
          .child(Label::new(tr("You are all caught up")).text_color(muted)),
      )
    })
}
