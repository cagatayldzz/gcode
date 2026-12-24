//! The trust page of Settings: the projects the user trusts and the secrets each may receive, with a button to take either back.

use crate::strings::{tr, trf};
use crate::{
  components::{display_path, icon_tile},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use ws_storage::{Grant, ProcessKind};

/// How the kinds of process that get a secret are worded in the list.
pub(crate) fn describe_kinds(kinds: &[ProcessKind]) -> String {
  if kinds == ProcessKind::ALL {
    return tr("shells, scripts and agents").to_owned();
  }
  let names: Vec<&str> = kinds
    .iter()
    .map(|kind| match kind {
      ProcessKind::Shell => tr("shells"),
      ProcessKind::Script => tr("scripts"),
      ProcessKind::Agent => tr("agents"),
    })
    .collect();
  names.join(tr(" and "))
}

/// The trusted projects of the profile, each with the secrets it may receive.
pub(crate) struct TrustList {
  model: Entity<SettingsModel>,
  /// The window that stops what a revoked project's trust allowed (language servers, extension access).
  workspace: Entity<Workspace>,
  _observe: Subscription,
}

impl TrustList {
  /// Connect the page to the profile model and the workspace that applies a revocation.
  pub fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    // The list changes when trust or a grant changes in any window of the profile.
    let observe = cx.observe(&model, |_, _, cx| cx.notify());
    Self { model, workspace, _observe: observe }
  }
}

impl Render for TrustList {
  /// One block per trusted project: its folder, a button that takes its trust back, and the secrets it may receive.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let trust = self.model.read(cx).trust.clone();
    let blocks = trust.projects.iter().map(|project| {
      let access = trust.access_for(project);
      let folder = project.file_name().map_or_else(|| project.display().to_string(), |name| name.to_string_lossy().into_owned());
      let revoke_all = {
        let (workspace, project) = (self.workspace.clone(), project.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
          let project = project.clone();
          workspace.update(cx, |workspace, cx| workspace.revoke_trust_for(project, window, cx));
        }
      };
      let header = h_flex()
        .gap_3()
        .p_4()
        .items_center()
        .child(icon_tile("icons/shield-check.svg", Some(theme.success), &palette))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(folder).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(display_path(project)).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
        )
        .child(div().flex_none().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(match access.len() {
          0 => tr("No secrets").to_owned(),
          1 => tr("1 secret").to_owned(),
          count => trf("{count} secrets", &[&count]),
        }))
        .child(
          Button::new(SharedString::from(format!("trust-revoke-{}", project.display())))
            .label(tr("Revoke trust"))
            .small()
            .outline()
            .on_click(revoke_all),
        );
      // The secrets are chips under a line for each way of receiving them, so that many of them stay short.
      let mut kinds: Vec<String> = access.iter().map(|entry| describe_kinds(&entry.kinds)).collect();
      kinds.sort();
      kinds.dedup();
      let groups = kinds.into_iter().map(|kind| {
        let chips = access.iter().filter(|entry| describe_kinds(&entry.kinds) == kind).map(|entry| {
          let model = self.model.clone();
          let grant_project = project.clone();
          let secret = entry.secret.clone();
          let chip = h_flex()
            .h_6()
            .pl_2()
            .pr_1()
            .gap_1()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface_alt)
            .child(div().text_size(FONT_SIZE_SM).child(entry.secret.clone()));
          // Only the grants made for this project alone are taken back here; the others belong to the secret and are changed in Secrets.
          if !entry.project_grant {
            return chip.pr_2().child(Icon::empty().path("icons/lock.svg").size_3().text_color(theme.muted_foreground));
          }
          chip.child(
            Button::new(SharedString::from(format!("trust-remove-{}-{}", project.display(), entry.secret)))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/x.svg"))
              .tooltip(tr("Remove access"))
              .on_click(move |_, _, cx| {
                let result = model.update(cx, |model, cx| {
                  model.change_trust(
                    |trust| {
                      let own: Vec<Grant> = trust
                        .grants
                        .iter()
                        .filter(|grant| grant.secret == secret && grant.project.as_deref() == Some(grant_project.as_path()))
                        .cloned()
                        .collect();
                      for grant in own {
                        trust.revoke(&grant);
                      }
                    },
                    cx,
                  )
                });
                if let Err(error) = result {
                  crate::failures::save_failed(tr("the trust settings"), error, cx);
                }
              }),
          )
        });
        v_flex()
          .gap_1p5()
          .px_4()
          .py_3()
          .border_t_1()
          .border_color(palette.border)
          .child(div().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(trf("Given to {kind}", &[&kind])))
          .child(h_flex().flex_wrap().gap_1p5().children(chips))
      });
      v_flex()
        .id(SharedString::from(format!("trusted-project-{}", project.display())))
        .rounded_md()
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(header)
        .children(groups)
    });
    v_flex().gap_2().children(blocks).when(trust.projects.is_empty(), |list: Div| {
      list.child(
        Label::new(tr(
          "No project is trusted. Projects run no scripts, language servers or agent instructions, and receive no secrets, until you trust them.",
        ))
        .text_size(FONT_SIZE_SM)
        .text_color(theme.muted_foreground),
      )
    })
  }
}
