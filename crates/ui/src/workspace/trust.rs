//! Workspace trust: which projects may run their own tasks, scripts and agent instructions, and which credentials they may receive.
//! Everything is denied until the user approves it, and approval is per project and per profile.

use super::*;
use std::rc::Rc;

/// What to do once the user has trusted a project.
type AfterTrust = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
  /// Trusts the active project after the user confirms.
  pub(super) fn trust_project(&mut self, _: &TrustProject, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure("Open a project before trusting it."), cx);
      return;
    };
    if self.project_trusted(&root, cx) {
      window.push_notification(Notification::info("This project is already trusted."), cx);
      return;
    }
    self.ask_to_trust(root, "run its code", |_, _, _| {}, window, cx);
  }

  /// Takes trust, and every credential granted to the active project, back. Processes already running keep what they received.
  pub(super) fn revoke_project_trust(&mut self, _: &RevokeProjectTrust, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else { return };
    self.revoke_trust_for(root, window, cx);
  }

  /// Takes trust, and every credential granted to the project at `root`, back, and stops what that trust allowed: the project's
  /// language servers and formatters, and the extensions' use of its repository account.
  pub(crate) fn revoke_trust_for(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let key = Self::trust_key(&root);
    let result = self.settings.update(cx, |model, cx| model.change_trust(|trust| trust.distrust(&key), cx));
    // Extensions lose the capabilities that need trust at once.
    self.sync_contributed(cx);
    // Language servers and formatters run code from the project, so they stop with its trust.
    if self.projects.active.as_ref().is_some_and(|active| Self::trust_key(active) == key) {
      for panel in self.editor_panels() {
        panel.update(cx, |editor, cx| editor.disable_language_servers(cx));
      }
    }
    match result {
      Ok(()) => window.push_notification(
        Notification::info("This project is no longer trusted. Its credentials were taken back and its language servers stopped."),
        cx,
      ),
      Err(error) => window.push_notification(crate::failure(format!("Could not save the trust settings: {error}")), cx),
    }
    cx.notify();
  }

  /// Asks whether to trust the project at `root` and, when the user agrees, remembers it and runs `then`. `purpose` finishes the
  /// sentence "Trust this project to …" in the dialog.
  pub(crate) fn ask_to_trust(
    &mut self,
    root: PathBuf,
    purpose: &'static str,
    then: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let description: SharedString = format!(
      "Trusting {} lets it {purpose}: its tasks, scripts, Git hooks and configured programs, language servers, formatters and the instructions it gives to agents. A project you did not write can run anything on this computer. Git uses your connected account for it, and secrets are still shared only where you allow them.",
      display_path(&root)
    )
    .into();
    let workspace = cx.entity();
    let then: AfterTrust = Rc::new(then);
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, root, then) = (workspace.clone(), root.clone(), then.clone());
      alert.centered_modal().title("Trust this project?").description(description.clone()).confirm().ok_text("Trust").on_ok(move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          // The user may have switched projects while the dialog was open; trust is recorded for the project that was asked about.
          let key = Workspace::trust_key(&root);
          let result = this.settings.update(cx, |model, cx| model.change_trust(|trust| trust.trust(&key), cx));
          if let Err(error) = result {
            window.push_notification(crate::failure(format!("Could not save the trust settings: {error}")), cx);
          }
          if this.projects.active.as_ref() == Some(&root) {
            // Extensions that were refused a capability read again now that the project is trusted.
            this.sync_contributed(cx);
            // Trust also approves the project's language servers and formatters.
            this.apply_language_approval(window, cx);
            then(this, window, cx);
          }
        });
        true
      })
    });
  }
}
