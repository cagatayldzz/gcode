//! Workspace trust: which projects may run their own tasks, scripts and agent instructions, and which credentials they may receive.
//! Everything is denied until the user approves it, and approval is per project and per profile.

use super::*;
use crate::strings::{tr, trf};
use crate::trust_gate::Permission;
use std::rc::Rc;

/// What to do once the user has trusted a project.
type AfterTrust = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
  /// Trusts the active project after the user confirms.
  pub(super) fn trust_project(&mut self, _: &TrustProject, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(crate::failure(tr("Open a project before trusting it.")), cx);
      return;
    };
    if self.project_trusted(&root, cx) {
      window.push_notification(Notification::info(tr("This project is already trusted.")), cx);
      return;
    }
    self.ask_to_trust(root, tr("run its code"), |_, _, _| {}, window, cx);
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
        Notification::info(tr("This project is no longer trusted. Its credentials were taken back and its language servers stopped.")),
        cx,
      ),
      Err(error) => window.push_notification(crate::failure(trf("Could not save the trust settings: {error}", &[&error])), cx),
    }
    cx.notify();
  }

  /// Asks for what is missing before an assistant starts, and runs `then` once the user agreed.
  pub(crate) fn ask_permission(
    &mut self,
    permission: Permission,
    then: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    match permission {
      Permission::Trust(root) => self.ask_to_trust(root, tr("start an assistant in it"), then, window, cx),
      Permission::FullAccess(root) => self.ask_full_access(root, then, window, cx),
    }
  }

  /// Asks once per project whether agents may act there without asking.
  fn ask_full_access(
    &mut self,
    root: PathBuf,
    then: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let folder: SharedString = display_path(&root).into();
    let workspace = cx.entity();
    let then: AfterTrust = Rc::new(then);
    window.open_alert_dialog(cx, move |alert, _, cx| {
      let (workspace, root, then) = (workspace.clone(), root.clone(), then.clone());
      let title = h_flex()
        .gap_2()
        .items_center()
        .child(Icon::empty().path("icons/shield-off.svg").size_5().text_color(cx.theme().warning))
        .child(tr("Allow full access?"));
      let body =
        trf("Agents with full access run commands and change files in {folder}, and elsewhere on this computer, without asking.", &[&folder]);
      alert.centered_modal().title(title).description(body).confirm().ok_text(tr("Allow full access")).ok_variant(ButtonVariant::Danger).on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| {
            let key = Workspace::trust_key(&root);
            let result = this.settings.update(cx, |model, cx| model.change_trust(|trust| trust.confirm_full_access(&key), cx));
            match result {
              // The dialog closes first, so that what follows may open the next one.
              Ok(()) => this.after_dialog(then.clone(), window, cx),
              Err(error) => window.push_notification(crate::failure(trf("Could not save the trust settings: {error}", &[&error])), cx),
            }
          });
          true
        },
      )
    });
  }

  /// Runs `then` once the dialog that was answered is gone.
  fn after_dialog(&mut self, then: AfterTrust, window: &mut Window, cx: &mut Context<Self>) {
    cx.defer_in(window, move |this, window, cx| then(this, window, cx));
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
    let folder: SharedString = display_path(&root).into();
    let workspace = cx.entity();
    let then: AfterTrust = Rc::new(then);
    window.open_alert_dialog(cx, move |alert, _, cx| {
      let (workspace, root, then) = (workspace.clone(), root.clone(), then.clone());
      let title = h_flex().gap_2().items_center().child(Icon::empty().path("icons/shield-check.svg").size_5()).child(tr("Trust this project?"));
      let body = trust_details(folder.clone(), purpose, cx);
      // The details are the dialog's body, not its description: the kit draws a description muted and tight under the title,
      // which is meant for a sentence and would gray out everything here and crowd the folder against the question.
      alert.centered_modal().title(title).child(body).confirm().ok_text(tr("Trust project")).on_ok(move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          // The user may have switched projects while the dialog was open; trust is recorded for the project that was asked about.
          let key = Workspace::trust_key(&root);
          let result = this.settings.update(cx, |model, cx| model.change_trust(|trust| trust.trust(&key), cx));
          if let Err(error) = result {
            window.push_notification(crate::failure(trf("Could not save the trust settings: {error}", &[&error])), cx);
            return;
          }
          if this.projects.active.as_ref() == Some(&root) {
            // Extensions that were refused a capability read again now that the project is trusted.
            this.sync_contributed(cx);
            // Trust also approves the project's language servers and formatters.
            this.apply_language_approval(window, cx);
          }
          this.after_dialog(then.clone(), window, cx);
        });
        true
      })
    });
  }
}

/// The body of the trust question: the folder, what trusting it lets it run, and what stays protected.
fn trust_details(folder: SharedString, purpose: &'static str, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let rows = [
    ("icons/terminal.svg", tr("Tasks, scripts and Git hooks")),
    ("icons/code.svg", tr("Language servers, formatters and configured programs")),
    ("icons/bot.svg", tr("The instructions it gives to agents")),
  ];
  let rows = rows.map(|(icon, label)| {
    h_flex().gap_2().items_center().child(Icon::empty().path(icon).size_4().flex_none().text_color(muted)).child(div().min_w_0().child(label))
  });
  v_flex()
    .gap_3()
    .child(
      h_flex()
        .gap_2()
        .items_center()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(crate::theme::raised(palette.surface_alt, cx))
        .child(Icon::empty().path("icons/folder.svg").size_4().flex_none().text_color(muted))
        .child(div().min_w_0().truncate().font_family(cx.theme().mono_font_family.clone()).child(folder)),
    )
    .child(div().child(trf("Trusting it lets it {purpose}, which includes:", &[&purpose])))
    .child(v_flex().gap_1p5().children(rows))
    .child(
      h_flex()
        .gap_2()
        .items_start()
        .px_2p5()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().warning.opacity(0.4))
        .bg(cx.theme().warning.opacity(0.1))
        .child(Icon::empty().path("icons/triangle-alert.svg").size_4().flex_none().text_color(cx.theme().warning))
        .child(div().flex_1().min_w_0().text_xs().child(tr("A project you did not write can run anything on this computer."))),
    )
    .child(
      div().text_xs().text_color(muted).child(tr("Git uses your connected account for it, and secrets are still shared only where you allow them.")),
    )
}
