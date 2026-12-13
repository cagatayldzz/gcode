//! The trust page of Settings: the projects the user trusts and the secrets each may receive, with a button to take either back.

use crate::{
  components::display_path,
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
    return "shells, scripts and agents".to_owned();
  }
  let names: Vec<&str> = kinds
    .iter()
    .map(|kind| match kind {
      ProcessKind::Shell => "shells",
      ProcessKind::Script => "scripts",
      ProcessKind::Agent => "agents",
    })
    .collect();
  names.join(" and ")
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
        .items_center()
        .child(Icon::empty().path("icons/shield-check.svg").size_5().text_color(theme.success))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(folder).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(display_path(project)).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
        )
        .child(
          Button::new(SharedString::from(format!("trust-revoke-{}", project.display()))).label("Revoke trust").small().outline().on_click(revoke_all),
        );
      let rows = access.iter().map(|entry| {
        let model = self.model.clone();
        let grant_project = project.clone();
        let secret = entry.secret.clone();
        let mut row = h_flex().gap_2().items_center().pl_8().child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(entry.secret.clone()).text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM))
            .child(Label::new(format!("Given to {}", describe_kinds(&entry.kinds))).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
        );
        // Only the grants made for this project alone are taken back here; the others belong to the secret and are changed in Secrets.
        if entry.project_grant {
          row = row.child(
            Button::new(SharedString::from(format!("trust-remove-{}-{}", project.display(), entry.secret)))
              .label("Remove access")
              .small()
              .ghost()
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
                  ws_activity::error("ui", || format!("Could not save the trust settings: {error}"));
                }
              }),
          );
        } else {
          row = row.child(Label::new("Set in Secrets").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground));
        }
        row
      });
      v_flex()
        .id(SharedString::from(format!("trusted-project-{}", project.display())))
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(palette.surface_alt)
        .child(header)
        .children(rows)
        .when(access.is_empty(), |block| {
          block.child(Label::new("No secret is given to this project.").text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).pl_8())
        })
    });
    v_flex().gap_2().children(blocks).when(trust.projects.is_empty(), |list: Div| {
      list.child(
        Label::new(
          "No project is trusted. Projects run no scripts, language servers or agent instructions, and receive no secrets, until you trust them.",
        )
        .text_size(FONT_SIZE_SM)
        .text_color(theme.muted_foreground),
      )
    })
  }
}
