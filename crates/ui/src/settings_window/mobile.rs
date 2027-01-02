//! The cards of the Mobile page: the switch for mobile access and, while it is on, the code a phone is paired with.

use super::{card, row, SettingsWindow};
use crate::remote::{
  renew_remote_pairing, set_remote_enabled, set_remote_merge, set_remote_settings, set_remote_terminals, set_remote_tool_servers, set_remote_trusted,
  RemoteAccess,
};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    switch::Switch,
    v_flex, Sizable as _,
  },
  *,
};

impl SettingsWindow {
  /// The switch for mobile access, with why it could not be turned on.
  pub(super) fn mobile_access_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let remote = cx.try_global::<RemoteAccess>();
    let on = remote.is_some_and(RemoteAccess::enabled);
    let error = remote.and_then(RemoteAccess::error).cloned();
    let switch =
      Switch::new("mobile-access").accessibility_label(tr("mobileAccess")).checked(on).on_click(|value, _, cx| set_remote_enabled(*value, cx));
    let description = error.unwrap_or_else(|| trf("mobileAccessHint", &[&ws_product::NAME]).into());
    card(&palette, vec![row("icons/smartphone.svg", tr("mobileAccess"), description, switch, cx)])
  }

  /// The code a phone is paired with, while mobile access has made one.
  pub(super) fn mobile_pair_card(&self, cx: &App) -> Option<Div> {
    let palette = colors(cx);
    let pairing = cx.try_global::<RemoteAccess>().and_then(RemoteAccess::pairing).map(|pairing| (pairing.link.clone(), pairing.code.clone()));
    let (link, code) = pairing?;
    let copied = link.clone();
    let copy = Button::new("mobile-copy-link")
      .small()
      .outline()
      .label(tr("viewCopyLink"))
      .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string())));
    let renew = Button::new("mobile-renew").small().ghost().label(tr("mobileRenew")).on_click(|_, _, cx| renew_remote_pairing(cx));
    let scan = v_flex()
      .gap_3()
      .p_4()
      .items_center()
      .child(img(code).size_64())
      .child(Label::new(tr("mobileScan")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .child(h_flex().gap_2().child(copy).child(renew));
    Some(card(&palette, vec![scan]))
  }

  /// The switch that lets paired phones type into terminals, which is off until it is used.
  pub(super) fn phone_terminals(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let on = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::terminals_allowed);
    let switch = Switch::new("mobile-terminals")
      .accessibility_label(tr("mobileTerminalsAllow"))
      .checked(on)
      .on_click(|value, _, cx| set_remote_terminals(*value, cx));
    // Merging is allowed apart from typing, since it changes what is published.
    let merge = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::merge_allowed);
    let merging =
      Switch::new("mobile-merge").accessibility_label(tr("mobileMergeAllow")).checked(merge).on_click(|value, _, cx| set_remote_merge(*value, cx));
    let terminals = row(None, tr("mobileTerminalsAllow"), tr("mobileTerminalsHint"), switch, cx);
    // Tool servers start programs for assistants, so they have a switch of their own as well.
    let servers = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::tool_servers_allowed);
    let managing = Switch::new("mobile-tool-servers")
      .accessibility_label(tr("mobileToolServersAllow"))
      .checked(servers)
      .on_click(|value, _, cx| set_remote_tool_servers(*value, cx));
    let merging = row(None, tr("mobileMergeAllow"), tr("mobileMergeHint"), merging, cx);
    // Settings include the spending limits, so changing them is allowed apart as well.
    let settings = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::settings_allowed);
    let changing = Switch::new("mobile-settings")
      .accessibility_label(tr("mobileSettingsAllow"))
      .checked(settings)
      .on_click(|value, _, cx| set_remote_settings(*value, cx));
    let servers = row(None, tr("mobileToolServersAllow"), tr("mobileToolServersHint"), managing, cx);
    let trusted = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::phones_trusted);
    let trusting = Switch::new("mobile-trusted")
      .accessibility_label(tr("mobileTrustAllow"))
      .checked(trusted)
      .on_click(|value, _, cx| set_remote_trusted(*value, cx));
    let trusting = row(None, tr("mobileTrustAllow"), tr("mobileTrustHint"), trusting, cx);
    card(&palette, vec![trusting, terminals, merging, servers, row(None, tr("mobileSettingsAllow"), tr("mobileSettingsHint"), changing, cx)])
  }

  /// The folders in which a paired phone may add projects. Without one, it can add none.
  pub(super) fn project_folders(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let rows: Vec<Div> = crate::remote_projects::folders()
      .into_iter()
      .map(|folder| {
        let path = SharedString::from(folder.to_string_lossy().into_owned());
        let remove = Button::new(SharedString::from(format!("mobile-folder-remove-{path}")))
          .small()
          .ghost()
          .label(tr("commonRemove"))
          .on_click(move |_, _, cx| crate::remote_projects::set_folder(folder.clone(), false, cx));
        row(None, tr("commonFolder"), path, remove, cx)
      })
      .collect();
    let add = Button::new("mobile-folder-add").small().ghost().label(tr("mobileFoldersAdd")).on_click(|_, _, cx| {
      let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: None });
      cx.spawn(async move |cx| {
        let Ok(Ok(Some(folders))) = picked.await else { return };
        cx.update(|cx| {
          for folder in folders {
            crate::remote_projects::set_folder(folder, true, cx);
          }
        });
      })
      .detach();
    });
    let empty = rows.is_empty();
    v_flex()
      .gap_2()
      .child(Label::new(tr("mobileFoldersHint")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .children((!empty).then(|| card(&palette, rows)))
      .child(h_flex().child(add))
  }

  /// The local servers with a switch each. Only those switched on can be opened on the phone.
  pub(super) fn shared_servers(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let rows: Vec<Div> = crate::remote_previews::listed(cx)
      .into_iter()
      .map(|server| {
        let (port, name) = (server.port, server.name.clone());
        let switch = Switch::new(("mobile-preview", u32::from(port)))
          .accessibility_label(trf("mobilePreviewShare", &[&port]))
          .checked(server.shared)
          .on_click(move |value, _, cx| crate::remote_previews::share(port, &name, *value, cx));
        row(None, tr("mobilePreviewServer"), format!("localhost:{port} · {}", server.name), switch, cx)
      })
      .collect();
    let look =
      Button::new("mobile-preview-look").small().ghost().label(tr("mobilePreviewLook")).on_click(|_, _, cx| crate::remote_previews::look(cx));
    let empty = rows.is_empty();
    v_flex()
      .gap_2()
      .child(Label::new(tr(if empty { "mobilePreviewNone" } else { "mobilePreviewHint" })).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .children((!empty).then(|| card(&palette, rows)))
      .child(h_flex().child(look))
  }
}
