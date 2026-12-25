//! Connected accounts (GitHub, GitLab, Azure DevOps): the helpers every part of the interface shares, and the list in Settings.

use crate::settings_window::look::{empty, tile, Tint};
use crate::strings::{tr, trf};
use crate::{
  settings::{keychain_namespace_of, SettingsModel},
  theme::{colors, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{collections::HashSet, path::Path};
use ws_hosting::{copy_token, Account, Accounts, Capability, KeychainStore, Provider};
use ws_storage::{Profile, ProfileList};

/// The icon of a hosting service.
pub(crate) fn provider_icon(provider: Provider) -> &'static str {
  match provider {
    Provider::GitHub => "icons/github.svg",
    Provider::GitLab => "icons/server.svg",
    Provider::AzureDevOps => "icons/cloud.svg",
  }
}

/// The login Git gets for an HTTPS address: the connected account that serves its host. `None` for an SSH address (the user's
/// own keys apply) or when no account serves the host. Reads the Keychain, so call it off the interface thread.
pub(crate) fn credentials_for_url(accounts: &Accounts, url: &str) -> Option<ws_git::Credentials> {
  if !url.starts_with("http") {
    return None;
  }
  let (connection, _) = accounts.for_remote(url, &accounts.keychain())?;
  let (username, password) = connection.git_login();
  ws_git::Credentials::for_url(url, username, password)
}

/// The login Git gets for the remote of the repository at `root` (see [`credentials_for_url`]).
pub(crate) fn credentials_for_repository(accounts: &Accounts, root: &Path) -> Option<ws_git::Credentials> {
  credentials_for_url(accounts, &ws_git::remote_url(root)?)
}

/// The accounts in Settings: one row each with a button to disconnect it, and a button to connect another.
pub(crate) struct AccountsList {
  model: Entity<SettingsModel>,
  /// The window that does what the buttons ask; the dialogs open in the window the button is in.
  workspace: Entity<Workspace>,
  /// Keys of the accounts whose permissions are shown under their row.
  expanded: HashSet<String>,
  /// The accounts connected in the other profiles, each with the first profile that has it.
  elsewhere: Vec<(Profile, Account)>,
  /// An import runs, which has to end before another starts.
  importing: bool,
  _read: Task<()>,
  _observe: Subscription,
}

impl AccountsList {
  /// Connect the accounts page to the profile model and the workspace actions.
  pub fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    // The list changes when an account is connected or removed in any window of the profile.
    let observe = cx.observe(&model, |_, _, cx| cx.notify());
    // The other profiles' files are read once, off the interface thread, each time the settings open.
    let own = model.read(cx).profile.id.clone();
    let work = cx.background_executor().spawn(async move { accounts_elsewhere(&own) });
    let read = cx.spawn(async move |this, cx| {
      let found = work.await;
      let _ = this.update(cx, |this, cx| {
        this.elsewhere = found;
        cx.notify();
      });
    });
    Self { model, workspace, expanded: HashSet::new(), elsewhere: Vec::new(), importing: false, _read: read, _observe: observe }
  }

  /// Connects accounts of other profiles here too: each token is copied to this profile's Keychain entries, then the account is
  /// listed. The other profile keeps its own.
  fn import(&mut self, accounts: Vec<(Profile, Account)>, window: &mut Window, cx: &mut Context<Self>) {
    if std::mem::replace(&mut self.importing, true) {
      return;
    }
    let to = self.model.read(cx).accounts.keychain();
    let wanted: Vec<(KeychainStore, Account)> =
      accounts.into_iter().map(|(profile, account)| (KeychainStore::new(keychain_namespace_of(&profile, cx)), account)).collect();
    // The Keychain is reached through a system program, so the tokens are copied in the background.
    let work = cx.background_executor().spawn(async move {
      wanted
        .into_iter()
        .map(|(from, account)| {
          let copied = copy_token(&account.key(), &from, &to);
          (account, copied)
        })
        .collect::<Vec<_>>()
    });
    cx.spawn_in(window, async move |this, cx| {
      let results = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.importing = false;
        for (account, copied) in results {
          match copied {
            Ok(()) => this.model.update(cx, |model, cx| {
              model.accounts.add(account);
              if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
                crate::failures::save_failed(tr("commonTheAccounts"), error, cx);
              }
              cx.notify();
            }),
            Err(error) => window.push_notification(crate::failure(trf("connectionsImportFailed", &[&describe(&account), &error])), cx),
          }
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// The accounts of other profiles that this one does not have, each with a button that brings it over.
  fn render_elsewhere(&self, connected: &[Account], cx: &mut Context<Self>) -> Option<Div> {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let offered: Vec<(Profile, Account)> =
      self.elsewhere.iter().filter(|(_, account)| !connected.iter().any(|own| own.key() == account.key())).cloned().collect();
    if offered.is_empty() {
      return None;
    }
    let every = (offered.len() > 1).then(|| {
      let offered = offered.clone();
      Button::new("account-import-all")
        .label(tr("connectionsImportAll"))
        .small()
        .outline()
        .disabled(self.importing)
        .on_click(cx.listener(move |this, _, window, cx| this.import(offered.clone(), window, cx)))
    });
    let heading = h_flex()
      .pt_4()
      .gap_2()
      .items_center()
      .child(div().flex_1().child(Label::new(tr("connectionsOtherProfiles")).font_weight(FontWeight::SEMIBOLD)))
      .children(every);
    let rows = offered.into_iter().map(|(profile, account)| {
      let key = account.key();
      let from = trf("connectionsInProfile", &[&account.label(), &profile.name]);
      h_flex()
        .gap_3()
        .px_3()
        .py_2()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(palette.border)
        .child(tile(provider_icon(account.provider), Tint::of(account.provider.label()), cx))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(account.provider.label()).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(from).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
        )
        .child(
          Button::new(SharedString::from(format!("account-import-{key}")))
            .label(tr("commonImport"))
            .small()
            .outline()
            .disabled(self.importing)
            .on_click(cx.listener(move |this, _, window, cx| this.import(vec![(profile.clone(), account.clone())], window, cx))),
        )
    });
    Some(v_flex().gap_2().child(heading).children(rows))
  }
}

/// The accounts every profile but `own` has connected, without repeats.
fn accounts_elsewhere(own: &str) -> Vec<(Profile, Account)> {
  let mut seen = HashSet::new();
  ProfileList::load(&ProfileList::default_path())
    .profiles
    .into_iter()
    .filter(|profile| profile.id != own)
    .flat_map(|profile| Accounts::load(&profile.accounts_path()).items.into_iter().map(move |account| (profile.clone(), account)))
    .filter(|(_, account)| seen.insert(account.key()))
    .collect()
}

impl Render for AccountsList {
  /// Display connected accounts and the actions available for each provider.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let (accounts, rechecking) = {
      let shared = self.model.read(cx);
      (shared.accounts.items.clone(), shared.rechecking.clone())
    };
    // Built first: the rows below hold the context until they are drawn.
    let elsewhere = self.render_elsewhere(&accounts, cx);
    let rows = accounts.iter().map(|account| {
      let key = account.key();
      let checking = rechecking.contains(&key);
      let open = self.expanded.contains(&key);
      let row = h_flex()
        .id(SharedString::from(format!("account-{key}")))
        .gap_3()
        .px_3()
        .py_2()
        .items_center()
        .rounded_xl()
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
          Button::new(SharedString::from(format!("account-permissions-{key}")))
            .small()
            .ghost()
            .icon(Icon::empty().path(if open { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }))
            .tooltip(if open { tr("connectionsHidePermissions") } else { tr("connectionsShowPermissions") })
            .on_click({
              let key = key.clone();
              cx.listener(move |this, _, _, cx| {
                if !this.expanded.remove(&key) {
                  this.expanded.insert(key.clone());
                }
                cx.notify();
              })
            }),
        )
        .child(Icon::empty().path(provider_icon(account.provider)).size_5().text_color(theme.muted_foreground))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(account.provider.label()).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(account.label()).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
        )
        .child(Button::new(SharedString::from(format!("account-reconnect-{key}"))).label(tr("commonReconnect")).small().outline().on_click({
          let key = key.clone();
          let model = self.model.clone();
          let workspace = self.workspace.clone();
          move |_, window, cx| {
            let existing = model.read(cx).accounts.items.iter().find(|account| account.key() == key).cloned();
            workspace.update(cx, |workspace, cx| workspace.open_connect_account(existing, window, cx));
          }
        }))
        .child(Button::new(SharedString::from(format!("account-remove-{key}"))).label(tr("connectionsDisconnect")).small().outline().on_click({
          let key = key.clone();
          let workspace = self.workspace.clone();
          move |_, window, cx| {
            let key = key.clone();
            workspace.update(cx, |workspace, cx| workspace.remove_account(key, window, cx));
          }
        }));
      // While a permission is missing, an alert stays under the account until a check finds it fixed.
      let alert = account.issue.clone().map(|issue| {
        let key = key.clone();
        let workspace = self.workspace.clone();
        let tokens_url = account.tokens_url();
        let guide = account.provider.token_guide();
        let needed = guide.permissions.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
        v_flex()
          .gap_2()
          .p_3()
          .rounded_md()
          .border_1()
          .border_color(theme.warning)
          .bg(theme.warning.opacity(0.08))
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(Icon::empty().path("icons/triangle-alert.svg").size_4().text_color(theme.warning))
              .child(Label::new(tr("connectionsAccountNeeds")).font_weight(FontWeight::SEMIBOLD)),
          )
          .child(Label::new(issue).text_size(FONT_SIZE_SM))
          .child(Label::new(trf("connectionsCreateNew", &[&needed])).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(
                Button::new(SharedString::from(format!("account-recheck-{key}")))
                  .label(if checking { tr("commonChecking") } else { tr("commonCheckAgain") })
                  .small()
                  .primary()
                  .loading(checking)
                  .disabled(checking)
                  .on_click(move |_, window, cx| {
                    let key = key.clone();
                    workspace.update(cx, |workspace, cx| workspace.recheck_account(key, window, cx));
                  }),
              )
              .child(
                Button::new(SharedString::from(format!("account-tokens-{}", account.key())))
                  .small()
                  .outline()
                  .icon(Icon::empty().path("icons/external-link.svg"))
                  .tooltip(tr("connectionsOpenToken"))
                  .on_click(move |_, _, cx| cx.open_url(&tokens_url)),
              ),
          )
      });
      // What the app uses the token for, and whether the last check found it lacking.
      let permissions = open.then(|| {
        let guide = account.provider.token_guide();
        let status = match &account.issue {
          Some(_) => ("icons/triangle-alert.svg", theme.warning, tr("connectionsPermissionMissing")),
          None => ("icons/check.svg", theme.success, tr("connectionsNoMissing")),
        };
        v_flex()
          .gap_1p5()
          .px_3()
          .py_2()
          .ml_8()
          .rounded_md()
          .border_1()
          .border_color(palette.border)
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(Icon::empty().path(status.0).size_4().text_color(status.1))
              .child(Label::new(status.2).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD)),
          )
          .children(guide.permissions.iter().map(|(name, usage)| {
            v_flex()
              .child(Label::new(*name).text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM))
              .child(Label::new(*usage).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
          }))
          .child(Label::new(guide.note).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
          .child(feature_line(account.provider, true, tr("connectionsWorksAccount")))
          .children(
            Capability::ALL
              .iter()
              .any(|capability| !account.provider.supports(*capability))
              .then(|| feature_line(account.provider, false, tr("connectionsNotAvailable"))),
          )
      });
      v_flex().gap_1().child(row).children(permissions).children(alert)
    });
    v_flex()
      .gap_2()
      .child(h_flex().child(
        Button::new("connect-account").label(tr("connectionsConnectAccount")).icon(Icon::empty().path("icons/plus.svg")).small().outline().on_click(
          {
            let workspace = self.workspace.clone();
            move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.open_connect_account(None, window, cx))
          },
        ),
      ))
      .children(rows)
      .when(accounts.is_empty(), |list| list.child(empty(("icons/key-round.svg", Tint::Yellow), tr("connectionsNoAccount"), cx)))
      .children(elsewhere)
  }
}

/// "Works with this account: pull requests, reviews": the features the app offers for the service, or does not.
fn feature_line(provider: Provider, supported: bool, heading: &str) -> impl IntoElement {
  let names =
    Capability::ALL.iter().filter(|capability| provider.supports(**capability) == supported).map(|capability| capability.label()).collect::<Vec<_>>();
  Label::new(trf("connectionsHeading", &[&heading, &(names.join(", "))])).text_size(FONT_SIZE_SM)
}

/// How an account is named in a message.
pub(crate) fn describe(account: &Account) -> String {
  format!("{} ({})", account.provider.label(), account.label())
}
