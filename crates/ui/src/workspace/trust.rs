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

  /// Takes trust, and every credential granted to the project, back. Processes already running keep what they received.
  pub(super) fn revoke_project_trust(&mut self, _: &RevokeProjectTrust, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.as_ref().map(|root| Self::trust_key(root)) else { return };
    let result = self.settings.update(cx, |model, cx| model.change_trust(|trust| trust.distrust(&root), cx));
    match result {
      Ok(()) => window.push_notification(Notification::info("This project is no longer trusted. Its credentials were taken back."), cx),
      Err(error) => window.push_notification(crate::failure(format!("Could not save the trust settings: {error}")), cx),
    }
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
      "Trusting {} lets it {purpose}: its tasks, scripts and the instructions it gives to agents. A project you did not write can run anything on this computer. Credentials are still shared only where you allow them.",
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
            then(this, window, cx);
          }
        });
        true
      })
    });
  }
}
